use serde_json::{Value, json};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn studio_mcp_publishes_one_project_and_never_replaces_it() {
    let dir = std::env::temp_dir().join(format!(
        "extrem-mcp-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    let scratch = Scratch(dir);
    let mut child = Command::new(env!("CARGO_BIN_EXE_studio"))
        .arg("--mcp")
        .env("HOME", &scratch.0)
        .env("USERPROFILE", &scratch.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let call = |id, name, arguments| {
        json!({"jsonrpc":"2.0", "id":id, "method":"tools/call",
               "params":{"name":name, "arguments":arguments}})
    };
    let plan = json!({"name":"La Passe","template":"ile",
                      "objects":[{"kind":"tree","x":2,"z":6}]});
    let requests = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
            "protocolVersion":"2025-11-25","capabilities":{},
            "clientInfo":{"name":"studio-world-tests","version":"1"}
        }}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        call(3, "world_templates", json!({})),
        call(4, "world_create", plan.clone()),
        call(5, "world_create", plan),
        call(
            6,
            "world_create",
            json!({"name":"../escape","template":"cour"}),
        ),
        call(
            7,
            "world_create",
            json!({
                "name":"Haut Vallon","template":"vallons",
                "terrain":{"seed":73,"relief":"marque"},
                "objects":[{"kind":"tree","x":10,"z":2}]
            }),
        ),
        call(
            8,
            "world_create",
            json!({
                "name":"Refuse","template":"vallons",
                "terrain":{"seed":10000,"relief":"marque"}
            }),
        ),
        call(
            9,
            "world_create",
            json!({
                "name":"Ancien Tunnel","template":"conduites",
                "souterrain":{"seed":73,"largeur":"etroit"}, "scenario":"exploration"
            }),
        ),
        call(
            10,
            "world_preview",
            json!({"name":"Apercu","template":"grotte"}),
        ),
        call(
            11,
            "world_preview",
            json!({"name":"../hors-racine","template":"cour"}),
        ),
    ];
    let mut input = child.stdin.take().unwrap();
    for request in requests {
        writeln!(input, "{request}").unwrap();
    }
    drop(input);
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let replies: Vec<Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(replies.len(), 11);
    for (i, reply) in replies.iter().enumerate() {
        assert_eq!(reply["id"], (i + 1) as u64);
    }
    assert_eq!(replies[1]["result"]["tools"].as_array().unwrap().len(), 6);
    assert_eq!(
        replies[2]["result"]["structuredContent"]["templates"]
            .as_array()
            .unwrap()
            .len(),
        9
    );
    assert_eq!(
        replies[3]["result"]["structuredContent"]["name"],
        "La Passe"
    );
    assert_eq!(replies[4]["result"]["isError"], true);
    assert_eq!(replies[5]["result"]["isError"], true);
    assert_eq!(
        replies[6]["result"]["structuredContent"]["name"],
        "Haut Vallon"
    );
    assert_eq!(replies[7]["error"]["code"], -32602);
    assert_eq!(
        replies[8]["result"]["structuredContent"]["name"],
        "Ancien Tunnel"
    );
    let preview = &replies[9]["result"]["structuredContent"];
    assert_eq!(preview["name"], "Apercu");
    assert_eq!(preview["published"], false);
    assert!(preview["entities"].as_u64().unwrap() > 0);
    assert_eq!(replies[10]["result"]["isError"], true);
    let projects = scratch.0.join("ExtremStudio").join("Projets");
    assert!(!projects.join("Apercu").exists());
    assert_eq!(std::fs::read_dir(&projects).unwrap().count(), 3);
    let project = projects.join("La Passe");
    assert!(
        std::fs::read_to_string(project.join("project.extrem"))
            .unwrap()
            .ends_with("Île\n")
    );
    let mut scenes = std::fs::read_dir(project.join("Scenes")).unwrap();
    let scene = std::fs::read_to_string(scenes.next().unwrap().unwrap().path()).unwrap();
    assert!(scene.contains("Goal"));
    assert!(scenes.next().is_none());
    let terrain = projects.join("Haut Vallon");
    assert!(
        std::fs::read_to_string(terrain.join("project.extrem"))
            .unwrap()
            .ends_with("Vallons\n")
    );
    let file = std::fs::read_dir(terrain.join("Scenes"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let scene = std::fs::read_to_string(file).unwrap();
    assert_eq!(scene.matches("Tuile ").count(), 81);
    assert!(scene.contains("Goal"));
}
