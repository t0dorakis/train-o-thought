use serde_json::{Value, json};
use std::{net::IpAddr, time::Duration};

#[derive(Clone)]
pub struct Engine {
    base: String,
    agent: ureq::Agent,
}
#[derive(serde::Deserialize)]
pub struct Models {
    pub models: Vec<String>,
    pub fast: String,
    pub slow: String,
    pub voices: Option<Vec<String>>,
    pub voice: Option<String>,
}

#[derive(Debug)]
pub struct Offer {
    pub text: String,
    pub used: usize,
    pub ms: u64,
    pub model: String,
    pub tier: &'static str,
}
impl Offer {
    pub fn rest(&self) -> &str {
        &self.text[self.used..]
    }
}
impl Engine {
    pub fn new() -> Option<Self> {
        let base =
            std::env::var("TOT_ENGINE_URL").unwrap_or_else(|_| "http://127.0.0.1:8765".into());
        let uri: ureq::http::Uri = base.parse().ok()?;
        let host = uri.host()?.trim_matches(['[', ']']);
        if uri.scheme_str() != Some("http")
            || !(host == "localhost" || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback()))
        {
            return None;
        }
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(45)))
            .build()
            .into();
        Some(Self {
            base: base.trim_end_matches('/').to_owned(),
            agent,
        })
    }
    pub fn post<T: serde::de::DeserializeOwned>(&self, route: &str, body: Value) -> Option<T> {
        self.agent
            .post(format!("{}/{route}", self.base))
            .send_json(body)
            .ok()?
            .body_mut()
            .with_config()
            .limit(8 * 1024 * 1024)
            .read_json()
            .ok()
    }
    pub fn suggest(&self, text: String, tier: &'static str) -> Option<Offer> {
        let mut res = self
            .agent
            .post(format!("{}/suggest", self.base))
            .send_json(json!({"text":text,"tier":tier}))
            .ok()?;
        let body: Value = res
            .body_mut()
            .with_config()
            .limit(1024 * 1024)
            .read_json()
            .ok()?;
        Some(Offer {
            text: body["suggestion"].as_str()?.into(),
            model: body["model"].as_str()?.into(),
            used: 0,
            ms: body["ms"].as_u64()?,
            tier,
        })
    }
    pub fn models(&self, switch: Option<(&str, String)>) -> Option<Models> {
        let url = format!("{}/models", self.base);
        let mut response = match switch {
            None => self.agent.get(url).call(),
            Some((field, value)) => self.agent.post(url).send_json(json!({(field): value})),
        }
        .ok()?;
        response
            .body_mut()
            .with_config()
            .limit(1024 * 1024)
            .read_json()
            .ok()
    }
    pub fn feedback(&self, offer: Offer, accepted: bool) {
        let this = self.clone();
        std::thread::spawn(move || {
            let _ = this.agent.post(format!("{}/feedback", this.base)).send_json(json!({"suggestion":offer.text,"accepted":accepted,"tier":offer.tier,"model":offer.model}));
        });
    }
}
pub fn context(before: &str) -> String {
    let start = before.char_indices().rev().nth(7999).map_or(0, |(i, _)| i);
    before[start..].into()
}
