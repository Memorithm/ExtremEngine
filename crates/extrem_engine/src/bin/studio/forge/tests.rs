use super::*;

fn refused(edit: impl FnOnce(&mut Value)) -> String {
    let mut plan: Value = serde_json::from_str(DOOR).unwrap();
    edit(&mut plan);
    preview(json!({"object": plan})).unwrap_err().to_string()
}

#[test]
fn examples_are_valid_plans() -> Result<()> {
    for text in [DOOR, MILL] {
        let summary = preview(json!({"object": serde_json::from_str::<Value>(text)?}))?;
        assert_eq!(summary["valid"], true);
        assert_eq!(summary["animations"].as_array().unwrap().len(), 1);
    }
    Ok(())
}

#[test]
fn refusals_name_the_field_to_correct() {
    for (message, wanted) in [
        (refused(|p| p["script"] = json!("import os")), "script"),
        (
            refused(|p| p["parts"][0]["shape"]["size"][1] = json!(900)),
            "montants, size",
        ),
        (refused(|p| p["parts"][2]["name"] = json!("../a")), "../a"),
        (
            refused(|p| p["parts"][3]["parent"] = json!("poignee")),
            "parent",
        ),
        (
            refused(|p| p["parts"][0]["name"] = json!("objet")),
            "réservé",
        ),
        (
            refused(|p| p["parts"][1]["name"] = json!("montants")),
            "Deux pièces",
        ),
        (
            refused(|p| p["parts"][1]["material"] = json!("or")),
            "« or »",
        ),
        (
            refused(|p| p["parts"][3]["array"]["count"] = json!(4000)),
            "array.count",
        ),
        (
            refused(|p| p["materials"][0]["color"] = json!("rouge")),
            "#rrggbb",
        ),
        (
            refused(|p| p["animations"][0]["tracks"][0]["part"] = json!("toit")),
            "« toit »",
        ),
        (
            refused(|p| p["animations"][0]["tracks"][0]["keys"][1]["value"] = json!([1, 2, 3])),
            "angle en degrés",
        ),
        (
            refused(|p| p["animations"][0]["tracks"][0]["keys"][1]["t"] = json!(9)),
            "piste battant, t",
        ),
        (
            refused(|p| p["behavior"]["animation"] = json!("fermer")),
            "« fermer »",
        ),
        (refused(|p| p["name"] = json!("  ")), "name"),
        (
            refused(|p| {
                p["parts"][1]["shape"] = json!({"kind": "extrude", "depth": 0.1,
                    "outline": [[0, 0], [2, 1], [1, 0], [0, 2]]});
            }),
            "se croise",
        ),
    ] {
        assert!(message.contains(wanted), "{wanted} absent de : {message}");
    }
}

#[test]
fn file_names_are_portable() {
    assert_eq!(plan::file_stem("Porte à éclisses !"), "Porte-a-eclisses");
    assert_eq!(plan::file_stem("../../x"), "x");
    assert_eq!(plan::file_stem("木"), "");
}

#[test]
fn a_published_model_never_replaces_another() -> Result<()> {
    let space = Workspace::new()?;
    std::fs::create_dir(space.file("Assets"))?;
    let folder = space.file("Assets");
    assert_eq!(publish(&folder, "Con", "glb", b"a")?, "Objet-Con.glb");
    assert_eq!(publish(&folder, "Con", "glb", b"b")?, "Objet-Con-2.glb");
    assert_eq!(std::fs::read(folder.join("Objet-Con.glb"))?, b"a");
    assert_eq!(assets::file_count(&folder)?, 2);
    assert_eq!(std::fs::read_dir(&folder)?.count(), 2);
    Ok(())
}

#[test]
fn tool_definitions_are_complete() {
    let tools: Value = serde_json::from_str(TOOLS).unwrap();
    for tool in tools.as_array().unwrap() {
        assert_eq!(tool["inputSchema"]["type"], "object");
        assert!(tool["description"].is_string());
    }
}
