//! Local, line-delimited MCP transport for the Studio world creator.
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};

const MAX_LINE: usize = 128 * 1024;
const LATEST: &str = "2025-11-25";

/// Answer of a tool: a structured value and optional PNG pictures that let the
/// model see what it made.
pub(super) struct Reply {
    pub value: Value,
    pub pictures: Vec<Vec<u8>>,
}

impl From<Value> for Reply {
    fn from(value: Value) -> Self {
        Self {
            value,
            pictures: Vec::new(),
        }
    }
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let word = chunk
            .iter()
            .enumerate()
            .fold(0u32, |w, (i, b)| w | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            text.push(if i <= chunk.len() {
                char::from(DIGITS[(word >> (18 - 6 * i)) as usize & 63])
            } else {
                '='
            });
        }
    }
    text
}

#[derive(Clone, Copy, Default)]
enum Session {
    #[default]
    AwaitInitialize,
    AwaitReady(&'static str),
    Ready(&'static str),
}

pub(super) fn run<F>(handler: F) -> io::Result<()>
where
    F: FnMut(&str, Value) -> Result<Reply, String>,
{
    serve(&mut io::stdin().lock(), &mut io::stdout().lock(), handler)
}

fn serve<R, W, F>(input: &mut R, output: &mut W, mut handler: F) -> io::Result<()>
where
    R: BufRead,
    W: Write,
    F: FnMut(&str, Value) -> Result<Reply, String>,
{
    let mut line = Vec::new();
    let mut session = Session::default();
    while let Some(too_long) = read_line(input, &mut line)? {
        let response = if too_long {
            Some(error(Value::Null, -32700, "Frame too large"))
        } else {
            match serde_json::from_slice::<Value>(&line) {
                Ok(request) => dispatch(request, &mut session, &mut handler),
                Err(_) => Some(error(Value::Null, -32700, "Invalid JSON")),
            }
        };
        if let Some(response) = response {
            serde_json::to_writer(&mut *output, &response)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
    Ok(())
}

fn read_line(input: &mut impl BufRead, line: &mut Vec<u8>) -> io::Result<Option<bool>> {
    line.clear();
    let mut too_long = false;
    loop {
        let available = input.fill_buf()?;
        if available.is_empty() {
            return Ok((too_long || !line.is_empty()).then_some(too_long));
        }
        let end = available.iter().position(|byte| *byte == b'\n');
        let count = end.unwrap_or(available.len());
        if !too_long && count <= MAX_LINE - line.len() {
            line.extend_from_slice(&available[..count]);
        } else {
            too_long = true;
        }
        input.consume(count + usize::from(end.is_some()));
        if end.is_some() {
            return Ok(Some(too_long));
        }
    }
}

fn success(id: Value, value: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": value})
}

fn error(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

fn negotiate(requested: &str) -> &'static str {
    match requested {
        "2024-11-05" => "2024-11-05",
        "2025-06-18" => "2025-06-18",
        _ => LATEST,
    }
}

fn tool_list() -> Value {
    let mut list = json!({"tools": [
        {
            "name": "world_templates",
            "description": "Lister les modèles de monde disponibles dans Extrem Studio.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
            "annotations": {"readOnlyHint": true, "destructiveHint": false, "openWorldHint": false}
        },
        {
            "name": "world_create",
            "description": "Créer un nouveau projet Extrem Studio sans écraser un projet existant.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": {"type": "string", "minLength": 1, "maxLength": 24},
                    "template": {"type": "string", "enum": ["prairie", "cour", "ile", "vallons", "labyrinthe", "grotte", "conduites", "montagne", "riviere"]},
                    "terrain": {
                        "description": "Options de Vallons, Montagne et Rivière.",
                        "type": "object",
                        "properties": {
                            "seed": {"type": "integer", "minimum": 0, "maximum": 9999},
                            "relief": {"type": "string", "enum": ["doux", "marque"]}
                        },
                        "required": ["seed", "relief"], "additionalProperties": false
                    },
                    "scenario": {"type": "string", "enum": ["parcours", "exploration"]},
                    "souterrain": {
                        "description": "Options de Labyrinthe, Grotte et Conduites.",
                        "type": "object",
                        "properties": {
                            "seed": {"type": "integer", "minimum": 0, "maximum": 9999},
                            "largeur": {"type": "string", "enum": ["etroit", "moyen", "large"]}
                        },
                        "required": ["seed", "largeur"], "additionalProperties": false
                    },
                    "objects": {
                        "type": "array", "maxItems": 32, "items": {
                            "type": "object",
                            "properties": {
                                "kind": {"type": "string", "enum": ["block", "wall", "platform", "tree", "conifere", "feuillu", "buisson", "start"]},
                                "x": {"type": "number", "minimum": -30, "maximum": 30},
                                "z": {"type": "number", "minimum": -30, "maximum": 30}
                            },
                            "required": ["kind", "x", "z"], "additionalProperties": false
                        }
                    }
                },
                "required": ["name", "template"], "additionalProperties": false
            },
            "annotations": {"readOnlyHint": false, "destructiveHint": false, "openWorldHint": false}
        }
    ]});
    let mut preview = list["tools"][1].clone();
    preview["name"] = json!("world_preview");
    preview["description"] =
        json!("Valider et prévisualiser un plan de monde sans créer de projet.");
    preview["annotations"]["readOnlyHint"] = json!(true);
    list["tools"]
        .as_array_mut()
        .expect("static tool list")
        .push(preview);
    let objects: Value =
        serde_json::from_str(super::forge::TOOLS).expect("static object tool list");
    if let (Some(tools), Value::Array(objects)) = (list["tools"].as_array_mut(), objects) {
        tools.extend(objects);
    }
    list
}

pub(super) fn valid_args(name: &str, args: &Value) -> bool {
    let Some(args) = args.as_object() else {
        return false;
    };
    if matches!(name, "world_templates" | "object_guide") {
        return args.is_empty();
    }
    // Object plans are checked by the forge, whose messages tell the model
    // which field to correct.
    if matches!(name, "object_preview" | "object_create") {
        return true;
    }
    if !args.keys().all(|k| {
        matches!(
            k.as_str(),
            "name" | "template" | "objects" | "terrain" | "souterrain" | "scenario"
        )
    }) {
        return false;
    }
    let Some(template) = args.get("template").and_then(Value::as_str) else {
        return false;
    };
    let Some((_, _, preset)) = super::starter::PRESETS
        .iter()
        .find(|(id, _, _)| *id == template)
    else {
        return false;
    };
    if !args.get("name").and_then(Value::as_str).is_some_and(|s| {
        !s.trim().is_empty() && s.chars().count() <= 24 && !s.chars().any(char::is_control)
    }) || !args
        .get("scenario")
        .is_none_or(|value| matches!(value.as_str(), Some("parcours" | "exploration")))
    {
        return false;
    }
    let settings = |key, field, choices: &[&str], permitted| {
        args.get(key).is_none_or(|value| {
            permitted
                && value.as_object().is_some_and(|v| {
                    v.len() == 2
                        && v.get("seed")
                            .and_then(Value::as_u64)
                            .is_some_and(|seed| seed <= u64::from(super::terrain::SEED_MAX))
                        && v.get(field)
                            .and_then(Value::as_str)
                            .is_some_and(|x| choices.contains(&x))
                })
        })
    };
    if !settings(
        "terrain",
        "relief",
        &["doux", "marque"],
        super::starter::landscape(*preset),
    ) || !settings(
        "souterrain",
        "largeur",
        &["etroit", "moyen", "large"],
        super::underground::preset(*preset),
    ) {
        return false;
    }
    args.get("objects").is_none_or(|value| {
        value.as_array().is_some_and(|objects| {
            objects.len() <= 32
                && objects.iter().all(|object| {
                    object.as_object().is_some_and(|obj| {
                        obj.len() == 3
                            && matches!(
                                obj.get("kind").and_then(Value::as_str),
                                Some(
                                    "block"
                                        | "wall"
                                        | "platform"
                                        | "tree"
                                        | "conifere"
                                        | "feuillu"
                                        | "buisson"
                                        | "start"
                                )
                            )
                            && ["x", "z"].iter().all(|key| {
                                obj.get(*key)
                                    .and_then(Value::as_f64)
                                    .is_some_and(|p| (-30.0..=30.0).contains(&p))
                            })
                    })
                })
        })
    })
}

fn dispatch(
    request: Value,
    session: &mut Session,
    handler: &mut impl FnMut(&str, Value) -> Result<Reply, String>,
) -> Option<Value> {
    let id = request.get("id").cloned();
    let method = request.get("method").and_then(Value::as_str);
    if request.get("jsonrpc").and_then(Value::as_str) != Some("2.0")
        || method.is_none()
        || id
            .as_ref()
            .is_some_and(|id| !(id.is_string() || id.is_i64() || id.is_u64()))
    {
        return Some(error(Value::Null, -32600, "Invalid request"));
    }
    let method = method.unwrap_or_default();
    let params = request.get("params");
    let Some(id) = id else {
        if let ("notifications/initialized", Session::AwaitReady(version)) = (method, *session) {
            *session = Session::Ready(version);
        }
        return None;
    };
    if method == "ping" {
        return Some(success(id, json!({})));
    }
    if method == "initialize" {
        if !matches!(session, Session::AwaitInitialize) {
            return Some(error(id, -32600, "Session already initialized"));
        }
        let Some(version) = params
            .and_then(|p| p.get("protocolVersion"))
            .and_then(Value::as_str)
        else {
            return Some(error(id, -32602, "Missing protocolVersion"));
        };
        let version = negotiate(version);
        *session = Session::AwaitReady(version);
        return Some(success(
            id,
            json!({
                "protocolVersion": version,
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "extrem-studio-world", "version": env!("CARGO_PKG_VERSION")}
            }),
        ));
    }
    let Session::Ready(version) = *session else {
        return Some(error(id, -32002, "Session not initialized"));
    };
    Some(match method {
        "tools/list" => success(id, tool_list()),
        "tools/call" => {
            let Some(name) = params.and_then(|p| p.get("name")).and_then(Value::as_str) else {
                return Some(error(id, -32602, "Missing tool name"));
            };
            if !matches!(
                name,
                "world_templates"
                    | "world_preview"
                    | "world_create"
                    | "object_guide"
                    | "object_preview"
                    | "object_create"
            ) {
                return Some(error(id, -32602, "Unknown tool"));
            }
            let args = params
                .and_then(|p| p.get("arguments"))
                .cloned()
                .unwrap_or_else(|| json!({}));
            if !valid_args(name, &args) {
                return Some(error(id, -32602, "Invalid tool arguments"));
            }
            match handler(name, args) {
                Ok(Reply { value, pictures }) => {
                    let mut content = vec![json!({"type": "text", "text": value.to_string()})];
                    content.extend(pictures.iter().map(|png| {
                        json!({"type": "image", "mimeType": "image/png", "data": base64(png)})
                    }));
                    let mut result = json!({"content": content});
                    if version >= "2025-06-18" && value.is_object() {
                        result["structuredContent"] = value;
                    }
                    success(id, result)
                }
                Err(message) => success(
                    id,
                    json!({
                        "content": [{"type": "text", "text": message}], "isError": true
                    }),
                ),
            }
        }
        _ => error(id, -32601, "Method not found"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn invoke(
        source: &str,
        handler: impl FnMut(&str, Value) -> Result<Reply, String>,
    ) -> Vec<Value> {
        let mut output = Vec::new();
        serve(&mut Cursor::new(source), &mut output, handler).unwrap();
        String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    const START: &str = concat!(
        r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        "\n",
    );

    #[test]
    fn lists_and_calls_with_id_and_no_notification_output() {
        let source = format!(
            "{START}{}\n{}\n",
            r#"{"jsonrpc":"2.0","id":"list","method":"tools/list"}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"world_create","arguments":{"name":"Île","template":"ile","objects":[{"kind":"tree","x":-30,"z":30}]}}}"#
        );
        let replies = invoke(&source, |name, args| {
            assert_eq!(name, "world_create");
            assert_eq!(args["name"], "Île");
            Ok(json!({"created": true}).into())
        });
        assert_eq!(replies.len(), 3);
        assert_eq!(replies[0]["result"]["protocolVersion"], LATEST);
        assert_eq!(replies[1]["id"], "list");
        assert_eq!(replies[1]["result"]["tools"].as_array().unwrap().len(), 6);
        assert_eq!(replies[2]["result"]["structuredContent"]["created"], true);
    }

    #[test]
    fn never_calls_handler_for_invalid_frames_notifications_or_tools() {
        let source = format!(
            "{}\n{START}{}\n{}\n{}\n{}\n{}\n",
            r#"{"jsonrpc":"2.0","id":9,"method":"tools/list"}"#,
            r#"{"jsonrpc":"2.0","method":"tools/call","params":{"name":"world_templates"}}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"unknown"}}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"world_create","arguments":{"name":"A","template":"ile","objects":[{"kind":"wall","x":31,"z":0}]}}}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"world_create","arguments":{"name":"A","template":"ile","path":"/tmp"}}}"#,
            "not JSON"
        );
        let replies = invoke(&source, |_, _| panic!("never invoke handler"));
        assert_eq!(replies.len(), 6);
        for (index, code) in [
            (0, -32002),
            (2, -32602),
            (3, -32602),
            (4, -32602),
            (5, -32700),
        ] {
            assert_eq!(replies[index]["error"]["code"], code);
        }
    }

    #[test]
    fn drains_oversized_frame_and_resumes_at_newline() {
        let source = format!(
            "{}\n{START}{}\n",
            "x".repeat(MAX_LINE + 1),
            r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#
        );
        let replies = invoke(&source, |_, _| panic!("never invoke handler"));
        assert_eq!(replies.len(), 3);
        assert_eq!(replies[0]["error"]["code"], -32700);
        assert_eq!(replies[2]["result"], json!({}));
    }

    #[test]
    fn tool_error_and_older_version_text_result() {
        let source = format!(
            "{}\n{}\n{}\n{}\n",
            r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2024-11-05"}}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"world_templates"}}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"world_create","arguments":{"name":"A","template":"ile"}}}"#
        );
        let replies = invoke(&source, |name, _| {
            if name == "world_templates" {
                Ok(json!({"templates": ["ile"]}).into())
            } else {
                Err("Le projet existe déjà".into())
            }
        });
        assert_eq!(replies[0]["result"]["protocolVersion"], "2024-11-05");
        assert!(replies[1]["result"].get("structuredContent").is_none());
        assert_eq!(replies[2]["result"]["isError"], true);
    }

    #[test]
    fn pictures_follow_the_text_in_base64() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        let source = format!(
            "{START}{}\n",
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"object_create","arguments":{}}}"#
        );
        let replies = invoke(&source, |_, _| {
            Ok(Reply {
                value: json!({"file": "a"}),
                pictures: vec![b"png".to_vec()],
            })
        });
        let content = &replies[1]["result"]["content"];
        assert_eq!(content[0]["type"], "text");
        assert_eq!(content[1]["type"], "image");
        assert_eq!(content[1]["data"], "cG5n");
    }
}
