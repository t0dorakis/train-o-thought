//! Small loopback HTTP fixtures; use real app requests but no weights or user files.
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

pub const ALTS: [&str; 3] = [
    "We wandered down to the river.",
    "We were sitting by the water.",
    "We walked along the dark river.",
];

pub struct Server {
    pub url: String,
    data: Arc<Mutex<Data>>,
    quit: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

#[derive(Clone, Copy)]
pub enum Mode {
    Context,
    Models,
    Installs,
    Late,
    Journey,
    States,
    Text,
    Off,
}

struct Data {
    mode: Mode,
    home: PathBuf,
    state: Value,
    catalog: Vec<Value>,
    requests: Vec<(String, Value)>,
    failed_words: bool,
    transfers: Vec<(String, bool)>,
    transfer_time: u64,
}

pub const BASE: &str = "gemma-4-E2B-Q4_K_M";
pub const OTHER: &str = "gemma-4-E4B-Q4_K_M";
pub const LFM: &str = "lfm2.5-2.6b-base-Q4_K_M";
pub const WORDS: &str = "words-gemma-4-E2B-Q4_K_M";
pub const DREAM: &str = "dream-v0-base-7b-Q4_K_M";
const BASE_SIZE: u64 = 3_426_654_596;
const DREAM_SIZE: u64 = 4_683_088_903;

impl Server {
    pub fn new(home: &Path, mode: Mode, port: u16) -> Self {
        let installs = matches!(mode, Mode::Installs);
        let models = installs || matches!(mode, Mode::Models);
        let mut data = Data {
            mode,
            home: home.into(),
            state: json!({}),
            catalog: vec![],
            requests: vec![],
            failed_words: false,
            transfers: vec![],
            transfer_time: if installs { 2400 } else { 700 },
        };
        if models || matches!(mode, Mode::Context) {
            fs::create_dir_all(home.join("samples")).unwrap();
            fs::write(
                home.join("samples/ferry.md"),
                "Some mornings the ferry left before the lights went out.",
            )
            .unwrap();
            fs::write(
                home.join("samples/winter.txt"),
                "The water kept the light long after evening.",
            )
            .unwrap();
            let prompt = home.join("prompt.md");
            fs::write(&prompt, "{{voice}}\n\n* * *\n\n{{draft}}").unwrap();
            data.state = json!({"model":BASE,"models":[{"id":BASE,"trial":false}],"temperature":0,"tokens":8,"texts":[],"prompt_path":prompt});
            if !models {
                data.state["models"] = json!([{"id":BASE,"trial":false},{"id":LFM,"trial":true},{"id":OTHER,"trial":false}]);
            }
            if installs {
                data.state["models"] = json!([]);
            }
            for (id, kind, installed, trial) in [
                (BASE, "completion", true, false),
                (OTHER, "completion", false, false),
                (LFM, "completion", false, true),
                (WORDS, "words", false, false),
                (DREAM, "diffusion", false, false),
            ] {
                let installed = installed && !installs;
                let download_id = if installs && id == WORDS { BASE } else { id };
                let size = match id {
                    DREAM => DREAM_SIZE,
                    OTHER => 5_335_289_308,
                    LFM => 1_674_468_360,
                    _ => BASE_SIZE,
                };
                data.catalog.push(json!({"id":id,"kind":kind,"size":size,"license":"Apache-2.0","installed":installed,"removable":installed,"trial":trial,"downloading":null,"download_id":download_id,"recommended": installs && id == BASE}));
            }
            data.scan();
        }
        let data = Arc::new(Mutex::new(data));
        let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let quit = Arc::new(AtomicBool::new(false));
        let shared = data.clone();
        let stop = quit.clone();
        let thread = thread::spawn(move || {
            for conn in listener.incoming() {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let shared = shared.clone();
                thread::spawn(move || {
                    let result = handle(conn.unwrap(), &shared);
                    if let Err(err) = result
                        && !matches!(
                            err.kind(),
                            io::ErrorKind::BrokenPipe
                                | io::ErrorKind::ConnectionReset
                                | io::ErrorKind::UnexpectedEof
                        )
                    {
                        panic!("fixture HTTP: {err}");
                    }
                });
            }
        });
        Self {
            url,
            data,
            quit,
            thread: Some(thread),
        }
    }
    pub fn requests(&self) -> Vec<(String, Value)> {
        self.data.lock().unwrap().requests.clone()
    }
    pub fn state(&self) -> Value {
        self.data.lock().unwrap().state.clone()
    }
    pub fn wait_installed(&self, id: &str) {
        let start = std::time::Instant::now();
        while !self
            .data
            .lock()
            .unwrap()
            .catalog
            .iter()
            .any(|m| m["id"] == id && m["installed"] == true)
        {
            assert!(
                start.elapsed() < Duration::from_secs(2),
                "fixture did not finish installing {id}"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    pub fn omit_auto_install(&self) {
        self.data.lock().unwrap().catalog[0]["recommended"] = json!(false);
    }

    pub fn clear(&self) {
        self.data.lock().unwrap().requests.clear();
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(self.url.trim_start_matches("http://"));
        self.thread.take().unwrap().join().unwrap();
    }
}

impl Data {
    fn scan(&mut self) {
        fn visit(dir: &Path, files: &mut Vec<PathBuf>) {
            for row in fs::read_dir(dir).unwrap().flatten() {
                let path = row.path();
                if path.is_dir() {
                    visit(&path, files);
                } else if matches!(
                    path.extension().and_then(|p| p.to_str()),
                    Some("md" | "txt")
                ) {
                    files.push(path);
                }
            }
        }
        let samples = self.home.join("samples");
        let mut files = vec![];
        visit(&samples, &mut files);
        files.sort();
        let old = self.state["texts"].as_array().unwrap();
        self.state["texts"] = json!(files.iter().map(|path| {
            let relative = path.strip_prefix(&samples).unwrap().to_str().unwrap();
            let sample = fs::read_to_string(path).unwrap();
            let old = old.iter().find(|t| t["path"] == relative);
            let share = old.and_then(|t| t["share"].as_f64()).unwrap_or(1.0);
            let on = old.and_then(|t| t["on"].as_bool()).unwrap_or(relative == "ferry.md");
            json!({"path":relative,"name":path.file_stem().unwrap().to_str().unwrap(),"share":share,"on":on,
                "chars":(sample.chars().count() as f64 * share).round_ties_even() as usize,
                "tokens":(sample.split_whitespace().count() as f64 * share).round_ties_even() as usize})
        }).collect::<Vec<_>>());
    }
}

fn reply(mut conn: TcpStream, status: u16, body: Value) -> io::Result<()> {
    let body = if body.is_null() {
        String::new()
    } else {
        body.to_string()
    };
    write!(
        conn,
        "HTTP/1.1 {status} Fixture\r\nContent-Length: {}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn stream(conn: &mut TcpStream) -> io::Result<()> {
    conn.write_all(
        b"HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nConnection: close\r\n\r\n",
    )
}

fn handle(mut conn: TcpStream, shared: &Mutex<Data>) -> io::Result<()> {
    let mut reader = BufReader::new(&mut conn);
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Ok(());
    }
    let mut fields = line.split_whitespace();
    let method = fields.next().unwrap().to_owned();
    let path = fields.next().unwrap().to_owned();
    let mut length = 0;
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
        if let Some((key, val)) = line.split_once(':')
            && key.eq_ignore_ascii_case("Content-Length")
        {
            length = val.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    let body: Value = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body).unwrap()
    };
    let mut d = shared.lock().unwrap();
    d.requests.push((path.clone(), body.clone()));
    match d.mode {
        Mode::Journey => {
            let result = match path.as_str() {
                "/health" => json!({"ok":true}),
                "/v1/completions" => {
                    let mut reply: Value = serde_json::from_str(include_str!(
                        "../../engine-rs/tests/fixtures/completion-success.json"
                    ))
                    .unwrap();
                    if body["prompt"]
                        .as_str()
                        .is_some_and(|p| p.ends_with(" a moment later"))
                    {
                        reply["choices"][0]["text"] = json!(" the lights went out.");
                    }
                    reply
                }
                "/alternatives" => {
                    json!({"candidates":[["strolling",-0.2],["moving",-0.8],["going",-1.2]]})
                }
                "/surprise" => {
                    let text = body["text"].as_str().unwrap_or_default();
                    let tokens: Vec<_> = text
                        .as_bytes()
                        .chunk_by(|a, b| {
                            (a.is_ascii_alphanumeric() || *a == b'_')
                                == (b.is_ascii_alphanumeric() || *b == b'_')
                        })
                        .scan(0, |end, v| {
                            let a = *end;
                            *end += v.len();
                            Some((a, *end, v[0]))
                        })
                        .filter(|(_, _, b)| b.is_ascii_alphanumeric() || *b == b'_')
                        .map(|(a, b, _)| json!([a, b, -2]))
                        .collect();
                    json!({"tokens":tokens})
                }
                _ => return reply(conn, 404, Value::Null),
            };
            return reply(conn, 200, result);
        }
        Mode::Late => {
            drop(d);
            return if path == "/suggest" {
                thread::sleep(Duration::from_millis(450));
                reply(
                    conn,
                    200,
                    json!({"id":"stale","suggestion":" river","model":"stub","ms":450}),
                )
            } else {
                reply(conn, 204, Value::Null)
            };
        }
        Mode::States | Mode::Text | Mode::Off => {
            let mode = d.mode;
            drop(d);
            return match path.as_str() {
                "/diffuse" => {
                    let result = diffuse(conn, mode);
                    if result.is_err() {
                        shared
                            .lock()
                            .unwrap()
                            .requests
                            .push(("/diffuse-closed".into(), Value::Null));
                    }
                    result
                }
                "/surprise" => {
                    let text = body["text"].as_str().unwrap_or_default();
                    let spans = text
                        .as_bytes()
                        .chunk_by(|a, b| a.is_ascii_alphabetic() == b.is_ascii_alphabetic());
                    let words: Vec<_> = spans.scan(0,|n,v|{let start=*n;*n+=v.len();Some((start,*n,v))})
                        .filter(|(_,_,v)|v[0].is_ascii_alphabetic()).skip(1)
                        .map(|(start,end,v)|json!({"start":start,"end":end,"p":if v==b"river" {0.5} else {0.05}})).collect();
                    reply(conn, 200, json!({"words":words,"model":"fixture","ms":1}))
                }
                "/suggest" => reply(
                    conn,
                    200,
                    json!({"id":"none","suggestion":"","model":"","ms":0}),
                ),
                "/alternatives" => reply(
                    conn,
                    200,
                    json!({"p_original":0.02,"alternatives":[{"word":"strolling","p":0.004}]}),
                ),
                _ => reply(conn, if method == "GET" { 404 } else { 200 }, json!({})),
            };
        }
        _ => {}
    }
    let installs = matches!(d.mode, Mode::Installs);
    let models = installs || matches!(d.mode, Mode::Models);
    let value = match (method.as_str(), path.as_str()) {
        ("GET", "/settings") => d.state.clone(),
        ("GET", "/models") if models => json!(
            d.catalog
                .iter()
                .map(|entry| {
                    let mut entry = entry.clone();
                    let pos = d
                        .transfers
                        .iter()
                        .position(|(id, _)| entry["download_id"] == *id);
                    entry["queued"] = json!(pos.is_some_and(|p| p > 0));
                    if pos == Some(0) {
                        entry["downloading"] = json!(entry["size"].as_u64().unwrap() * 4 / 10);
                    }
                    entry
                })
                .collect::<Vec<_>>()
        ),
        ("POST", "/models/cancel") if models => {
            if let Some((_, cancel)) = d.transfers.iter_mut().find(|(id, _)| body["id"] == *id) {
                *cancel = true;
            }
            json!({"id":body["id"]})
        }
        ("POST", "/alternatives") if installs => {
            if d.catalog[0]["installed"] == false {
                return reply(
                    conn,
                    409,
                    json!({"error":"not installed","download":{"id":BASE,"size":BASE_SIZE}}),
                );
            }
            json!({"p_original":0.02,"alternatives":[{"word":"strolling","p":0.14}]})
        }
        ("POST", "/diffuse") if installs => {
            if !d
                .catalog
                .iter()
                .any(|row| row["id"] == DREAM && row["installed"] == true)
            {
                return reply(
                    conn,
                    503,
                    json!({"available":false,"error":"not installed","download":{"id":DREAM,"size":DREAM_SIZE}}),
                );
            }
            drop(d);
            return diffuse(conn, Mode::Text);
        }
        ("POST", "/settings") => {
            for (key, val) in body.as_object().unwrap() {
                if key == "texts" {
                    for edit in val.as_array().unwrap() {
                        let text = d.state["texts"]
                            .as_array_mut()
                            .unwrap()
                            .iter_mut()
                            .find(|t| t["path"] == edit["path"])
                            .unwrap();
                        text.as_object_mut()
                            .unwrap()
                            .extend(edit.as_object().unwrap().clone());
                    }
                } else {
                    d.state[key] = val.clone();
                }
            }
            d.scan();
            d.state.clone()
        }
        ("POST", "/models/delete") if models => {
            let entry = d
                .catalog
                .iter_mut()
                .find(|c| c["id"] == body["id"])
                .unwrap();
            entry["installed"] = json!(false);
            entry["removable"] = json!(false);
            d.state["models"]
                .as_array_mut()
                .unwrap()
                .retain(|m| m["id"] != body["id"]);
            json!({"id":body["id"],"installed":false})
        }
        ("POST", "/models/download") if models => {
            let id = body["id"].as_str().unwrap().to_owned();
            let queued = !d.transfers.is_empty();
            let total = d.catalog.iter().find(|row| row["id"] == id).unwrap()["size"]
                .as_u64()
                .unwrap();
            let duration = d.transfer_time;
            d.transfers.push((id.clone(), false));
            drop(d);
            stream(&mut conn)?;
            if queued {
                writeln!(conn, "{}", json!({"queued":true,"total":total}))?;
            }
            let mut started: Option<std::time::Instant> = None;
            loop {
                let mut d = shared.lock().unwrap();
                let pos = d.transfers.iter().position(|(key, _)| *key == id).unwrap();
                if d.transfers[pos].1 {
                    d.transfers.remove(pos);
                    return writeln!(conn, "{}", json!({"done":true,"cancelled":true}));
                }
                if pos == 0 {
                    if let Some(at) = started {
                        if at.elapsed() >= Duration::from_millis(duration) {
                            d.transfers.remove(pos);
                            break;
                        }
                    } else {
                        writeln!(
                            conn,
                            "{}",
                            json!({"bytes":total * 4 / 10 + 1,"total":total})
                        )?;
                        started = Some(std::time::Instant::now());
                    }
                }
                drop(d);
                thread::sleep(Duration::from_millis(15));
            }
            let mut d = shared.lock().unwrap();
            let i = d
                .catalog
                .iter()
                .position(|c| c["id"] == body["id"])
                .unwrap();
            if d.catalog[i]["kind"] == "words" && !d.failed_words {
                d.failed_words = true;
                return writeln!(
                    conn,
                    "{}",
                    json!({"done":true,"error":"download interrupted · click to resume"})
                );
            }
            let entry = &mut d.catalog[i];
            entry["installed"] = json!(true);
            entry["removable"] = json!(true);
            if entry["kind"] == "completion" {
                let row = json!({"id":entry["id"],"trial":entry["trial"]});
                d.state["models"].as_array_mut().unwrap().push(row);
            }
            if installs && id == BASE {
                d.catalog.iter_mut().find(|row| row["id"] == WORDS).unwrap()["installed"] =
                    json!(true);
            }
            return writeln!(conn, "{}", json!({"done":true,"bytes":total,"total":total}));
        }
        ("POST", "/rescan") => {
            d.scan();
            d.state.clone()
        }
        ("POST", "/context") => {
            let mut parts: Vec<_> = d.state["texts"].as_array().unwrap().iter().filter(|t|t["on"]==true)
                .map(|t|json!({"kind":"text","path":t["path"],"chars":t["chars"],"tokens":t["tokens"]})).collect();
            if !parts.is_empty() {
                parts.push(json!({"kind":"separator","chars":9,"tokens":3}));
            }
            let text = body["text"].as_str().unwrap();
            parts.push(json!({"kind":"draft","chars":text.chars().count(),"tokens":text.split_whitespace().count()}));
            json!({"tokens":parts.iter().map(|p|p["tokens"].as_u64().unwrap()).sum::<u64>(),"parts":parts,"context_window":131072})
        }
        ("POST", "/suggest") => {
            json!({"id":format!("offer-{}",d.requests.len()),"suggestion": if installs { "" } else { " stayed just above the water." },"model":d.state["model"],"ms":2})
        }
        ("POST", "/surprise") => json!({"words":[{"start":5,"end":10,"p":0.5}]}),
        ("POST", "/displayed" | "/feedback") => return reply(conn, 204, Value::Null),
        _ => return reply(conn, 404, Value::Null),
    };
    reply(conn, 200, value)
}

fn diffuse(mut conn: TcpStream, mode: Mode) -> io::Result<()> {
    if matches!(mode, Mode::Off) {
        return reply(
            conn,
            503,
            json!({"available":false,"error":"diffusion not available"}),
        );
    }
    stream(&mut conn)?;
    let mut frame = |line: Value| {
        thread::sleep(Duration::from_millis(60));
        writeln!(conn, "{line}")
    };
    frame(json!({"alts":ALTS.len(),"tokens":6,"steps":4}))?;
    for (i, text) in ALTS.iter().enumerate() {
        if i < 2 {
            thread::sleep(Duration::from_millis(400 + 100 * i as u64));
        }
        if matches!(mode, Mode::States) {
            let words: Vec<_> = text.split(' ').collect();
            let mut order: Vec<_> = (0..words.len()).collect();
            order.sort_by_key(|j| (j * 7 + 3) % words.len());
            for step in 1..=4 {
                let settled =
                    &order[..(words.len() as f64 * step as f64 / 4.).round_ties_even() as usize];
                let mut state: Vec<Value> = vec![];
                for (j, word) in words.iter().enumerate() {
                    if settled.contains(&j) {
                        let word = if j == 0 {
                            word.to_string()
                        } else {
                            format!(" {word}")
                        };
                        if let Some(last) = state.last_mut().filter(|v| v.is_string()) {
                            *last = json!(format!("{}{word}", last.as_str().unwrap()));
                        } else {
                            state.push(json!(word));
                        }
                    } else if let Some(last) = state.last_mut().filter(|v| v.is_number()) {
                        *last = json!(last.as_u64().unwrap() + 1);
                    } else {
                        state.push(json!(1));
                    }
                }
                frame(json!({"alt":i,"step":step,"state":state}))?;
            }
        }
        let mut final_frame = json!({"alt":i,"text":text,"keep":true});
        if matches!(mode, Mode::States) {
            final_frame["p"] = json!([0.65, 0.25, 0.1][i]);
        }
        frame(final_frame)?;
    }
    frame(json!({"done":true,"model":"fixture","ms":1}))
}
