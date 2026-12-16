//! An opt-in local inference request. The transport cannot resolve hostnames,
//! use proxies, follow redirects, or supply credentials.
use serde_json::{Value, json};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

const CAP: usize = 96 * 1024;
const HEAD_CAP: usize = 8 * 1024;
const BRIEF_CAP: usize = 4096;
const TIMEOUT: Duration = Duration::from_secs(45);

pub(super) type Reply = std::result::Result<Value, &'static str>;
pub(super) type Pending = Receiver<Reply>;

struct Settings {
    address: SocketAddr,
    model: String,
    brief: String,
}

impl Settings {
    fn new(address: &str, model: String, brief: String) -> Result<Self, &'static str> {
        let address: SocketAddr = address.parse().map_err(|_| "Adresse locale invalide")?;
        if !address.ip().is_loopback() || address.port() == 0 {
            return Err("Seule une adresse de bouclage avec port est autorisée");
        }
        if model.trim().is_empty()
            || model.len() > 128
            || model.chars().any(char::is_control)
            || brief.trim().is_empty()
            || brief.len() > BRIEF_CAP
            || brief.contains('\0')
        {
            return Err("Modèle absent ou brief invalide (4 Kio maximum)");
        }
        Ok(Self {
            address,
            model,
            brief,
        })
    }

    fn from_env() -> Result<Self, &'static str> {
        let address = std::env::var("EXTREM_STUDIO_MODEL_ADDR")
            .map_err(|_| "Configurez EXTREM_STUDIO_MODEL_ADDR")?;
        let model = std::env::var("EXTREM_STUDIO_MODEL_ID")
            .map_err(|_| "Configurez EXTREM_STUDIO_MODEL_ID")?;
        let brief = std::env::var("EXTREM_STUDIO_MODEL_BRIEF")
            .map_err(|_| "Configurez EXTREM_STUDIO_MODEL_BRIEF")?;
        Self::new(&address, model, brief)
    }

    fn payload(&self) -> String {
        let templates = super::starter::PRESETS.map(|(id, _, _)| id).join(", ");
        let system = format!(
            "Créez un plan de monde Extrem Studio. Renvoyez uniquement un objet JSON brut. \
             Champs: name (1 à 24 caractères), template (un parmi {templates}), scenario \
             (parcours ou exploration), objects (facultatif, jusqu’à 32 objets). \
             Chaque objet: kind (block, wall, platform, tree, conifere, feuillu, buisson ou start), \
             x et z (nombres entre -30 et 30). Pas d’autres champs, chemins ou commandes. \
             Exemple : {{\"name\":\"Jardin\",\"template\":\"prairie\",\"scenario\":\"exploration\"}}."
        );
        json!({
            "model": self.model,
            "stream": false,
            "max_tokens": 1024,
            "messages": [
                {"role":"system","content":system},
                {"role":"user","content":self.brief}
            ]
        })
        .to_string()
    }
}

pub(super) fn start() -> Result<Pending, &'static str> {
    let settings = Settings::from_env()?;
    let (send, receive) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("studio-local-model".into())
        .spawn(move || {
            let _ = send.send(request(settings));
        })
        .map_err(|_| "Impossible de préparer la requête locale")?;
    Ok(receive)
}

fn time_left(deadline: Instant) -> io::Result<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|value| !value.is_zero())
        .ok_or(io::ErrorKind::TimedOut.into())
}

fn request(settings: Settings) -> Reply {
    exchange(settings).map_err(|error| match error.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => "Délai du modèle local dépassé",
        io::ErrorKind::ConnectionRefused => "Service du modèle local indisponible",
        _ => "Réponse HTTP du modèle local refusée",
    })
}

fn exchange(settings: Settings) -> io::Result<Value> {
    let deadline = Instant::now() + TIMEOUT;
    let payload = settings.payload();
    let message = format!(
        "POST /v1/chat/completions HTTP/1.0\r\nHost: {}\r\nConnection: close\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
        settings.address,
        payload.len(),
        payload
    );
    let mut socket = TcpStream::connect_timeout(&settings.address, time_left(deadline)?)?;
    let mut remainder = message.as_bytes();
    while !remainder.is_empty() {
        socket.set_write_timeout(Some(time_left(deadline)?))?;
        let n = socket.write(remainder)?;
        if n == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        remainder = &remainder[n..];
    }
    let body = read_response(|| {
        socket.set_read_timeout(Some(time_left(deadline)?))?;
        let mut block = [0; 4096];
        let n = socket.read(&mut block)?;
        Ok((block, n))
    })?;
    model_plan(&body)
}

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

fn headers(bytes: &[u8]) -> io::Result<Option<usize>> {
    let text = std::str::from_utf8(bytes).map_err(|_| invalid())?;
    let mut lines = text.split("\r\n");
    let mut status = lines.next().ok_or_else(invalid)?.split(' ');
    if !matches!(status.next(), Some("HTTP/1.0" | "HTTP/1.1")) || status.next() != Some("200") {
        return Err(invalid());
    }
    let mut length = None;
    for line in lines {
        let (key, value) = line.split_once(':').ok_or_else(invalid)?;
        if key.eq_ignore_ascii_case("content-length") {
            if length.is_some() {
                return Err(invalid());
            }
            length = Some(
                value
                    .trim()
                    .parse::<usize>()
                    .ok()
                    .filter(|x| *x <= CAP)
                    .ok_or_else(invalid)?,
            );
        } else if key.eq_ignore_ascii_case("transfer-encoding")
            || key.eq_ignore_ascii_case("content-encoding")
        {
            return Err(invalid());
        }
    }
    Ok(length)
}

fn read_response(mut read: impl FnMut() -> io::Result<([u8; 4096], usize)>) -> io::Result<Vec<u8>> {
    let mut raw = Vec::new();
    let mut body = None;
    let mut search_from = 0;
    loop {
        let (data, n) = read()?;
        raw.extend_from_slice(&data[..n]);
        if body.is_none() {
            if let Some(i) = raw[search_from..].windows(4).position(|w| w == b"\r\n\r\n") {
                let i = i + search_from;
                if i > HEAD_CAP {
                    return Err(invalid());
                }
                body = Some((i + 4, headers(&raw[..i])?));
            } else if n == 0 || raw.len() > HEAD_CAP + 3 {
                return Err(invalid());
            } else {
                search_from = raw.len().saturating_sub(3);
            }
        }
        if let Some((start, length)) = body {
            let count = raw.len() - start;
            if count > CAP || length.is_some_and(|len| count > len) {
                return Err(invalid());
            }
            if length == Some(count) || (n == 0 && length.is_none()) {
                return Ok(raw.split_off(start));
            }
            if n == 0 {
                return Err(invalid());
            }
        }
    }
}

fn model_plan(body: &[u8]) -> io::Result<Value> {
    let envelope: Value = serde_json::from_slice(body).map_err(|_| invalid())?;
    let choices = envelope["choices"]
        .as_array()
        .filter(|choices| choices.len() == 1)
        .ok_or_else(invalid)?;
    let choice = &choices[0];
    if choice["finish_reason"] != "stop" || choice["message"]["role"] != "assistant" {
        return Err(invalid());
    }
    if !choice["message"]["tool_calls"].is_null() || !choice["message"]["function_call"].is_null() {
        return Err(invalid());
    }
    let content = choice["message"]["content"]
        .as_str()
        .filter(|text| text.len() <= 65536)
        .ok_or_else(invalid)?;
    serde_json::from_str(content).map_err(|_| invalid())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn read(bytes: &[u8]) -> io::Result<Vec<u8>> {
        let mut cursor = Cursor::new(bytes);
        read_response(|| {
            let mut chunk = [0; 4096];
            let n = cursor.read(&mut chunk[..3])?;
            Ok((chunk, n))
        })
    }

    #[test]
    fn local_model_rejects_non_loopback_and_credentials() {
        for address in [
            "0.0.0.0:80",
            "10.0.0.1:8080",
            "localhost:8080",
            "[::]:80",
            "user@127.0.0.1:80",
            "127.0.0.1:0",
            "[::ffff:127.0.0.1]:80",
        ] {
            assert!(Settings::new(address, "m".into(), "p".into()).is_err());
        }
        let configured = Settings::new("[::1]:8080", "model".into(), "Jardin".into()).unwrap();
        let payload: Value = serde_json::from_str(&configured.payload()).unwrap();
        assert_eq!(payload["messages"][1]["content"], "Jardin");
        assert_eq!(payload["stream"], false);
        assert!(Settings::new("127.0.0.1:80", "m".into(), "x".repeat(BRIEF_CAP + 1)).is_err());
    }

    #[test]
    fn local_model_checks_http_framing() {
        assert_eq!(
            read(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}").unwrap(),
            b"{}"
        );
        assert_eq!(read(b"HTTP/1.0 200 OK\r\n\r\n{}").unwrap(), b"{}");
        for bad in [
            &b"HTTP/1.1 307 x\r\nLocation: /other\r\n\r\n{}"[..],
            b"HTTP/1.1 200 OK\r\nContent-Length: 1000000\r\n\r\n{}",
            b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\n{}",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{}",
            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nContent-Length: 2\r\n\r\n{}",
        ] {
            assert!(read(bad).is_err());
        }
    }

    #[test]
    fn local_model_mock_returns_a_draft_over_loopback() {
        use std::io::{BufRead, BufReader};
        use std::net::TcpListener;

        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap().to_string();
        let mock = std::thread::spawn(move || {
            let (mut client, _) = server.accept().unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut input = BufReader::new(&mut client);
            let mut lines = (&mut input).lines();
            assert_eq!(
                lines.next().unwrap().unwrap(),
                "POST /v1/chat/completions HTTP/1.0"
            );
            let mut len = None;
            while let Ok(line) = lines.next().unwrap() {
                if line.is_empty() {
                    break;
                }
                if let Some(value) = line.strip_prefix("Content-Length: ") {
                    len = Some(value.parse::<usize>().unwrap());
                }
                assert!(!line.starts_with("Authorization"));
            }
            // Read the body through the existing buffered reader; using unbuffered
            // socket reads here could lose bytes read ahead with the headers.
            let mut body = vec![0; len.unwrap()];
            input.read_exact(&mut body).unwrap();
            let request: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(request["model"], "mock");
            assert_eq!(request["messages"][1]["content"], "Un jardin");
            let body = json!({"choices":[{"finish_reason":"stop",
                "message":{"role":"assistant","content":r#"{"name":"Jardin","template":"prairie"}"#}}]});
            let body = body.to_string();
            write!(
                input.get_mut(),
                "HTTP/1.0 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });
        let value = request(Settings::new(&address, "mock".into(), "Un jardin".into()).unwrap());
        mock.join().unwrap();
        let draft = super::super::projects::AiDraft::validate(value.unwrap()).unwrap();
        assert_eq!(draft.name, "Jardin");
    }

    #[test]
    fn local_model_plans_are_previewed_only_if_valid() {
        let mut response = json!({"choices":[{"finish_reason":"stop",
            "message":{"role":"assistant","content":r#"{"name":"Jardin","template":"prairie"}"#}}]});
        let plan = model_plan(&serde_json::to_vec(&response).unwrap()).unwrap();
        let draft = super::super::projects::AiDraft::validate(plan).unwrap();
        assert_eq!(draft.name, "Jardin");
        response["choices"][0]["message"]["content"] =
            json!(r#"{"name":"Jardin","template":"prairie","cmd":"print"}"#);
        let plan = model_plan(&serde_json::to_vec(&response).unwrap()).unwrap();
        assert!(super::super::projects::AiDraft::validate(plan).is_err());
        response["choices"][0]["message"]["tool_calls"] = json!([{}]);
        assert!(model_plan(&serde_json::to_vec(&response).unwrap()).is_err());
    }
}
