//! Standalone loopback fixture for the external completion supervisor tests.
use std::{
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    thread,
    time::Duration,
};

fn append(root: &Path, file: &str, text: impl std::fmt::Display) {
    writeln!(
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(root.join(file))
            .unwrap(),
        "{text}"
    )
    .unwrap();
}

fn serve(mut stream: TcpStream, root: &Path, incarnation: usize) -> std::io::Result<()> {
    let mut reader = BufReader::new(&mut stream);
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Ok(());
    }
    let request: Vec<_> = line.split_whitespace().map(str::to_owned).collect();
    let mut length = 0;
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    let unhealthy = root.join(format!("unhealthy-{incarnation}"));
    let wait = |name| {
        while root.join(name).exists() {
            thread::sleep(Duration::from_millis(20));
        }
    };
    let status = match request[1].as_str() {
        "/health" => {
            if unhealthy.exists() {
                503
            } else {
                200
            }
        }
        "/v1/completions" => {
            // These tests send plain ASCII, unescaped prompts.
            let body = std::str::from_utf8(&body).unwrap();
            let prompt = body
                .split_once("\"prompt\":\"")
                .unwrap()
                .1
                .split('"')
                .next()
                .unwrap();
            append(root, "calls", prompt);
            match prompt {
                "Hello" => {
                    wait("cold");
                    200
                }
                "wrong model" => 404,
                "hang" if incarnation == 1 => {
                    thread::sleep(Duration::from_secs(30));
                    200
                }
                "fail twice" => {
                    fs::write(unhealthy, "")?;
                    404
                }
                "repair" if incarnation == 1 => {
                    wait("hold-repair");
                    fs::write(unhealthy, "")?;
                    404
                }
                _ => 200,
            }
        }
        _ => panic!("unexpected fixture request: {request:?}"),
    };
    let body = if status == 200 && request[0] == "POST" {
        include_str!("completion-success.json")
    } else {
        ""
    };
    write!(
        stream,
        "HTTP/1.1 {status} Fixture\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    assert!(
        args.len() == 8
            && args[0] == "--host"
            && args[2] == "--port"
            && args[4] == "--model"
            && args[6..] == ["--prompt-cache-size", "4"]
    );
    let mut root = std::path::PathBuf::from(&args[5]);
    if root.is_file() {
        root.pop();
    }
    let listener = TcpListener::bind((args[1].as_str(), args[3].parse().unwrap())).unwrap();
    append(&root, "children", std::process::id());
    let incarnation = fs::read_to_string(root.join("children"))
        .unwrap()
        .lines()
        .count();
    for stream in listener.incoming() {
        let root = root.clone();
        thread::spawn(move || {
            let _ = serve(stream.unwrap(), &root, incarnation);
        });
    }
}
