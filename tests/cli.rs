use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_fixerupper"))
        .args(args)
        .output()
        .unwrap()
}

fn plan(command: &str, root: &Path) -> Value {
    let output = run(&[command, "--root", root.to_str().unwrap()]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn apply(command: &str, root: &Path, path: &Path, plan: &Value) -> std::process::Output {
    fs::write(path, serde_json::to_vec(plan).unwrap()).unwrap();
    run(&[
        command,
        "--root",
        root.to_str().unwrap(),
        "--apply-reviewed",
        path.to_str().unwrap(),
        "--confirm-isolated-copy",
    ])
}

fn example_form() -> Value {
    json!({"title":"Keep me","editor":{"groups":{"Legacy":["A","B"]},"views":{"View":{"keep":true}}},
        "pages":[null,{"objects":{
            "A":{"type":"listbox","top":20,"left":10,"width":100,"height":40,"focusable":false,"columns":[{"name":"colA","dataSource":"<>a"}]},
            "B":{"type":"listbox","top":20,"left":110,"width":15,"height":40,"scrollbarVertical":true,"columns":[{"name":"colB","dataSource":"<>b"}]},
            "Unrelated":{"type":"button","method":"ObjectMethods/keep.4dm"}},
            "entryOrder":["Unrelated","A","B"]}]})
}

#[test]
fn button_reviewed_apply_rejects_tampering_and_stale_sources() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Sources");
    fs::create_dir(&root).unwrap();
    let method = root.join("method.4dm");
    let original = "// ENABLE BUTTON(ignored)\n$s:=\"DISABLE BUTTON(ignored)\"\né:=1\n_O_ENABLE BUTTON(<>a)\n_O_DISABLE BUTTON:C193(*; \"my button\")\n_O_ENABLE BUTTON(*; $dynamic)\n";
    fs::write(&method, original).unwrap();
    let mut value = plan("enable-button", &root);
    assert_eq!(value["candidates"].as_array().unwrap().len(), 2);
    assert_eq!(value["skipped"].as_array().unwrap().len(), 1);
    value["candidates"][0]["approved"] = json!(true);
    let mut bad = value.clone();
    bad["candidates"][0]["replacement"] = json!("tampered");
    let reviewed = tmp.path().join("reviewed.json");
    assert!(!apply("enable-button", &root, &reviewed, &bad)
        .status
        .success());
    assert_eq!(fs::read_to_string(&method).unwrap(), original);
    let output = apply("enable-button", &root, &reviewed, &value);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(fs::read_to_string(&method)
        .unwrap()
        .contains("OBJECT SET ENABLED(<>a; True)"));
    assert!(!apply("enable-button", &root, &reviewed, &value)
        .status
        .success());
}

#[test]
fn button_skips_bare_calls_but_accepts_legacy_prefix_or_matching_command_id() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Sources");
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("method.4dm"),
        "ENABLE BUTTON(<>bareEnable)\nDISABLE BUTTON(*; \"bareDisable\")\n\
         ENABLE BUTTON:C192($button)\nDISABLE BUTTON:C193(<>button)\n",
    )
    .unwrap();

    let value = plan("enable-button", &root);
    assert_eq!(value["candidates"].as_array().unwrap().len(), 2);
    assert_eq!(value["skipped"].as_array().unwrap().len(), 2);
    assert!(value["skipped"]
        .as_array()
        .unwrap()
        .iter()
        .all(|item| item["reason"].as_str().unwrap().contains("project method")));
    assert_eq!(
        value["candidates"][0]["replacement"],
        "OBJECT SET ENABLED($button; True)"
    );
    assert_eq!(
        value["candidates"][1]["replacement"],
        "OBJECT SET ENABLED(<>button; False)"
    );
}

#[test]
fn rejects_unconfirmed_apply_and_reports_button_ambiguity() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Sources");
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("x.4dm"),
        "_O_ENABLE BUTTON:C193(<>a)\nACTIVER BOUTON:C192(<>a)\n_O_DISABLE BUTTON(\n<>a)\n",
    )
    .unwrap();
    let value = plan("enable-button", &root);
    assert_eq!(value["candidates"].as_array().unwrap().len(), 0);
    assert_eq!(value["skipped"].as_array().unwrap().len(), 3);
    assert!(!run(&[
        "enable-button",
        "--root",
        root.to_str().unwrap(),
        "--apply-reviewed",
        "plan.json"
    ])
    .status
    .success());
}

#[test]
fn form_plans_logs_applies_and_preserves_bom_and_unrelated_values() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Sources");
    let path = root.join("Forms/Example/form.4DForm");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let original = example_form();
    let text = serde_json::to_string_pretty(&original)
        .unwrap()
        .replace('\n', "\r\n");
    fs::write(
        &path,
        [b"\xef\xbb\xbf".as_slice(), text.as_bytes()].concat(),
    )
    .unwrap();
    let log = tmp.path().join("log.json");
    fs::write(&log, serde_json::to_vec(&json!({"messages":[{"form":"Example","object":"A","message":"Scrollable area compatibility mode not supported"},{"form":"Example","object":"Missing","message":"scrollable area not supported"}]})).unwrap()).unwrap();
    let output = run(&[
        "scrollable-area",
        "--root",
        root.to_str().unwrap(),
        "--log",
        log.to_str().unwrap(),
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["diagnostics"][0]["status"], "candidate");
    assert_eq!(value["diagnostics"][1]["status"], "no supported group");
    assert_eq!(
        value["candidates"][0]["discardedProperties"]["A"],
        json!(["focusable"])
    );
    value["candidates"][0]["approved"] = json!(true);
    let reviewed = tmp.path().join("reviewed.json");
    let mut bad = value.clone();
    bad["candidates"][0]["replacement"]["width"] = json!(999);
    assert!(!apply("scrollable-area", &root, &reviewed, &bad)
        .status
        .success());
    let output = apply("scrollable-area", &root, &reviewed, &value);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let bytes = fs::read(&path).unwrap();
    assert!(bytes.starts_with(b"\xef\xbb\xbf"));
    assert!(bytes
        .iter()
        .enumerate()
        .all(|(i, b)| *b != b'\n' || i > 0 && bytes[i - 1] == b'\r'));
    let changed: Value = serde_json::from_slice(&bytes[3..]).unwrap();
    assert_eq!(changed["title"], original["title"]);
    assert_eq!(
        changed["pages"][1]["objects"]["Unrelated"],
        original["pages"][1]["objects"]["Unrelated"]
    );
    assert_eq!(
        changed["pages"][1]["entryOrder"],
        json!(["Unrelated", "Legacy"])
    );
    assert_eq!(
        changed["pages"][1]["objects"]["Legacy"]["columns"][1]["width"],
        0
    );
    assert!(!apply("scrollable-area", &root, &reviewed, &value)
        .status
        .success());
}

#[test]
fn form_ambiguous_cases_are_never_proposed() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Sources");
    let path = root.join("TableForms/1/Input/form.4DForm");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    for (field, value) in [
        ("method", json!("object-method")),
        ("scrollbarVertical", json!("unexpected")),
        ("selectionMode", json!("multiple")),
    ] {
        let mut form = example_form();
        form["pages"][1]["objects"]["A"][field] = value;
        fs::write(&path, serde_json::to_vec(&form).unwrap()).unwrap();
        let value = plan("scrollable-area", &root);
        assert_eq!(value["candidates"].as_array().unwrap().len(), 0, "{field}");
        assert_eq!(value["skipped"].as_array().unwrap().len(), 1);
    }
}

#[test]
fn form_rejects_conflicts_overlaps_and_cross_page_groups() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Sources");
    let path = root.join("Forms/Example/form.4DForm");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut cases = Vec::new();
    let mut form = example_form();
    form["pages"][1]["objects"]["B"]["left"] = json!(109);
    cases.push((form, "overlapping"));
    let mut form = example_form();
    form["pages"][1]["entryOrder"] = json!(["A", "Unrelated", "B"]);
    cases.push((form, "entry order"));
    let mut form = example_form();
    form["editor"]["groups"]["Other"] = json!(["A", "Unrelated"]);
    cases.push((form, "another group"));
    let mut form = example_form();
    form["pages"][1]["objects"]["B"]["columns"][0]["name"] = json!("colA");
    cases.push((form, "duplicate column"));
    let mut form = example_form();
    let object = form["pages"][1]["objects"]
        .as_object_mut()
        .unwrap()
        .remove("B")
        .unwrap();
    form["pages"]
        .as_array_mut()
        .unwrap()
        .push(json!({"objects":{"B":object}}));
    cases.push((form, "span multiple pages"));
    for (form, reason) in cases {
        fs::write(&path, serde_json::to_vec(&form).unwrap()).unwrap();
        let value = plan("scrollable-area", &root);
        assert!(
            value["candidates"].as_array().unwrap().is_empty(),
            "{reason}"
        );
        assert!(
            value["skipped"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["reason"].as_str().unwrap().contains(reason)),
            "{reason}"
        );
    }
}

#[test]
fn stale_candidate_prevents_all_writes() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Sources");
    fs::create_dir(&root).unwrap();
    let a = root.join("a.4dm");
    let b = root.join("b.4dm");
    fs::write(&a, "_O_ENABLE BUTTON(<>a)\n").unwrap();
    fs::write(&b, "_O_DISABLE BUTTON(<>b)\n").unwrap();
    let mut value = plan("enable-button", &root);
    for candidate in value["candidates"].as_array_mut().unwrap() {
        candidate["approved"] = json!(true);
    }
    fs::write(&b, "_O_DISABLE BUTTON(<>changed)\n").unwrap();
    assert!(!apply(
        "enable-button",
        &root,
        &tmp.path().join("plan.json"),
        &value
    )
    .status
    .success());
    assert_eq!(fs::read_to_string(a).unwrap(), "_O_ENABLE BUTTON(<>a)\n");
}

#[cfg(unix)]
#[test]
fn symlinks_are_reported_and_not_followed() {
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Sources");
    let outside = tmp.path().join("outside");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("method.4dm"), "ENABLE BUTTON(<>x)\n").unwrap();
    symlink(&outside, root.join("linked")).unwrap();
    let value = plan("enable-button", &root);
    assert!(value["candidates"].as_array().unwrap().is_empty());
    assert_eq!(value["skipped"][0]["reason"], "symbolic link");
}

#[test]
fn mandatory_fields_apply_idempotently_without_changing_other_fields() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Sources");
    fs::create_dir(&root).unwrap();
    let catalog = root.join("catalog.4DCatalog");
    let xml = "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n<!DOCTYPE base SYSTEM \"http://www.4d.com/dtd/2007/base.dtd\">\r\n<base name=\"Example\"><table name=\"People\"><field name=\"Name\" type=\"String\" never_null=\"true\"><field_extra mandatory=\"true\"/></field><field name=\"Other\"><field_extra mandatory=\"false\"/></field><field name=\"Unknown\"><field_extra mandatory=\"1\"/></field></table></base>";
    fs::write(&catalog, xml).unwrap();
    let output = run(&["mandatory", "--root", root.to_str().unwrap()]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["candidates"].as_array().unwrap().len(), 1);
    assert_eq!(result["skipped"].as_array().unwrap().len(), 1);
    assert_eq!(fs::read_to_string(&catalog).unwrap(), xml);
    assert!(
        !run(&["mandatory", "--root", root.to_str().unwrap(), "--apply"])
            .status
            .success()
    );
    let output = run(&[
        "mandatory",
        "--root",
        root.to_str().unwrap(),
        "--apply",
        "--confirm-isolated-copy",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["applied"], 1);
    let changed = fs::read_to_string(&catalog).unwrap();
    assert!(changed.starts_with('\u{feff}'));
    assert!(
        changed.contains(r#"<field name="Name" type="String" not_null="true" never_null="false">"#)
    );
    assert!(changed.contains(r#"<field name="Other"><field_extra mandatory="false"/></field>"#));
    let output = run(&[
        "mandatory",
        "--root",
        root.to_str().unwrap(),
        "--apply",
        "--confirm-isolated-copy",
    ]);
    assert!(output.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["applied"],
        0
    );
    assert_eq!(fs::read_to_string(&catalog).unwrap(), changed);
}

#[test]
fn mandatory_rejects_malformed_catalog_without_writing() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("catalog.4DCatalog");
    let xml = r#"<base><table><field><field_extra mandatory="true"/></table></base>"#;
    fs::write(&path, xml).unwrap();
    let output = run(&[
        "mandatory",
        "--root",
        tmp.path().to_str().unwrap(),
        "--apply",
        "--confirm-isolated-copy",
    ]);
    assert!(!output.status.success());
    assert_eq!(fs::read_to_string(path).unwrap(), xml);
}

#[test]
fn radio_group_uses_fixerupper_fixture_and_rejects_ambiguous_prefixes() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Sources");
    let path = root.join("Forms/Radio/form.4DForm");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, include_bytes!("fixtures/grouped-radio.4DForm")).unwrap();
    let output = run(&[
        "radio-group",
        "--root",
        root.to_str().unwrap(),
        "--apply",
        "--confirm-isolated-copy",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["applied"], 1);
    let form: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for radio in form["pages"][1]["objects"].as_object().unwrap().values() {
        assert_eq!(radio["radioGroup"], "r");
    }
    let again = run(&[
        "radio-group",
        "--root",
        root.to_str().unwrap(),
        "--apply",
        "--confirm-isolated-copy",
    ]);
    assert_eq!(
        serde_json::from_slice::<Value>(&again.stdout).unwrap()["applied"],
        0
    );
    let mut ambiguous = form;
    ambiguous["pages"][1]["objects"]["Radio Button"]["dataSource"] = json!("different");
    fs::write(&path, serde_json::to_vec(&ambiguous).unwrap()).unwrap();
    let result = plan("radio-group", &root);
    assert!(result["candidates"].as_array().unwrap().is_empty());
    assert_eq!(
        result["skipped"][0]["reason"],
        "radio sources have ambiguous prefixes"
    );
}

#[test]
fn dark_mode_creates_rules_and_reports_removed_colors() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Sources");
    let path = root.join("Forms/Example/form.4DForm");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        &path,
        serde_json::to_vec(&json!({"pages":[{"objects":{
            "label":{"type":"text","stroke":"#000000","fill":"#FFFFFF","class":"existing"},
            "line":{"type":"line"},
            "other":{"type":"text","stroke":"#FF0000"}
        }}]}))
        .unwrap(),
    )
    .unwrap();
    let preview = plan("dark-mode", &root);
    assert_eq!(preview["candidates"].as_array().unwrap().len(), 2);
    assert!(!root.join("styleSheets.css").exists());
    let output = run(&[
        "dark-mode",
        "--root",
        root.to_str().unwrap(),
        "--apply",
        "--confirm-isolated-copy",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let form: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        form["pages"][0]["objects"]["label"]["class"],
        "existing normal"
    );
    assert!(form["pages"][0]["objects"]["label"].get("stroke").is_none());
    assert_eq!(form["pages"][0]["objects"]["other"]["stroke"], "#FF0000");
    assert!(fs::read_to_string(root.join("styleSheets.css"))
        .unwrap()
        .contains("prefers-color-scheme: dark"));
    let again = run(&[
        "dark-mode",
        "--root",
        root.to_str().unwrap(),
        "--apply",
        "--confirm-isolated-copy",
    ]);
    assert_eq!(
        serde_json::from_slice::<Value>(&again.stdout).unwrap()["applied"],
        0
    );
}

#[test]
fn highlight_button_uses_diagnostic_and_installs_support_assets() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Database.4dbase/Project/Sources");
    let path = root.join("Forms/test_highlight_button/form.4DForm");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, include_bytes!("fixtures/highlight-button.4DForm")).unwrap();
    let log = tmp.path().join("conversion.json");
    fs::write(&log, serde_json::to_vec(&json!({"messages":[
        {"form":"test_highlight_button","object":"bCancel","message":"Highlight buttons are unsupported and converted as invisible buttons. You may consider using 3D buttons instead."},
        {"form":"missing","object":"other","message":"'Background offset' 3D button style is not supported."}
    ]})).unwrap()).unwrap();
    let root_arg = root.to_str().unwrap();
    let log_arg = log.to_str().unwrap();
    let preview = run(&["highlight-button", "--root", root_arg, "--log", log_arg]);
    assert!(
        preview.status.success(),
        "{}",
        String::from_utf8_lossy(&preview.stderr)
    );
    let result: Value = serde_json::from_slice(&preview.stdout).unwrap();
    assert_eq!(result["candidates"].as_array().unwrap().len(), 1);
    assert_eq!(result["skipped"].as_array().unwrap().len(), 1);
    assert_eq!(result["supportFiles"].as_array().unwrap().len(), 2);
    let output = run(&[
        "highlight-button",
        "--root",
        root_arg,
        "--log",
        log_arg,
        "--apply",
        "--confirm-isolated-copy",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let form: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(
        form["pages"][1]["objects"]["bCancel"]["class"],
        "highlight-button"
    );
    assert!(form["pages"][1]["objects"]["Variable28"]
        .get("class")
        .is_none());
    let svg = tmp
        .path()
        .join("Database.4dbase/Resources/Images/library/highlight-button.svg");
    assert_eq!(
        fs::read(&svg).unwrap(),
        include_bytes!("../assets/highlight-button.svg")
    );
    let css = fs::read_to_string(root.join("styleSheets.css")).unwrap();
    assert!(css.contains("button.highlight-button"));
    let again = run(&[
        "highlight-button",
        "--root",
        root_arg,
        "--log",
        log_arg,
        "--apply",
        "--confirm-isolated-copy",
    ]);
    let result: Value = serde_json::from_slice(&again.stdout).unwrap();
    assert_eq!(result["applied"], 0);
    assert_eq!(result["files"], 0);
    fs::remove_file(svg).unwrap();
    let repair = run(&[
        "highlight-button",
        "--root",
        root_arg,
        "--log",
        log_arg,
        "--apply",
        "--confirm-isolated-copy",
    ]);
    assert!(repair.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&repair.stdout).unwrap()["files"],
        1
    );
}

#[test]
fn color_fixture_resolves_constants_and_reports_alternate_foreground_loss() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Sources");
    fs::create_dir(&root).unwrap();
    let method = root.join("method.4dm");
    let original = include_bytes!("fixtures/object-set-color.4dm");
    fs::write(&method, original).unwrap();
    let palette = tmp.path().join("colors.json");
    let colors: Vec<String> = (0..256).map(|i| format!("rgb({i},0,0)")).collect();
    fs::write(
        &palette,
        serde_json::to_vec(&json!({"indexed":colors})).unwrap(),
    )
    .unwrap();
    let root_arg = root.to_str().unwrap();
    let palette_arg = palette.to_str().unwrap();
    let output = run(&[
        "object-set-color",
        "--root",
        root_arg,
        "--palette",
        palette_arg,
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut plan: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(plan["candidates"].as_array().unwrap().len(), 2);
    assert_eq!(plan["skipped"].as_array().unwrap().len(), 2);
    assert!(plan["skipped"][0]["reason"]
        .as_str()
        .unwrap()
        .contains("alternate foreground"));
    assert_eq!(
        plan["candidates"][0]["replacement"],
        "OBJECT SET RGB COLORS(*; \"hide@\"; \"rgb(3,0,0)\"; \"rgb(0,0,0)\")"
    );
    plan["candidates"][0]["approved"] = json!(true);
    let reviewed = tmp.path().join("plan.json");
    fs::write(&reviewed, serde_json::to_vec(&plan).unwrap()).unwrap();
    let reviewed_arg = reviewed.to_str().unwrap();
    let output = run(&[
        "object-set-color",
        "--root",
        root_arg,
        "--palette",
        palette_arg,
        "--apply-reviewed",
        reviewed_arg,
        "--confirm-isolated-copy",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["applied"],
        1
    );
    assert!(fs::read_to_string(&method)
        .unwrap()
        .contains("OBJECT SET RGB COLORS(*; \"hide@\""));
    assert!(!run(&[
        "object-set-color",
        "--root",
        root_arg,
        "--palette",
        palette_arg,
        "--apply-reviewed",
        reviewed_arg,
        "--confirm-isolated-copy"
    ])
    .status
    .success());
}

#[test]
fn color_rejects_bad_palette_and_skips_dynamic_expressions() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Sources");
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("x.4dm"),
        "_O_OBJECT SET COLOR(<>button; $dynamic)\n",
    )
    .unwrap();
    let palette = tmp.path().join("colors.json");
    fs::write(&palette, r#"{"indexed":[]}"#).unwrap();
    assert!(!run(&[
        "object-set-color",
        "--root",
        root.to_str().unwrap(),
        "--palette",
        palette.to_str().unwrap()
    ])
    .status
    .success());
    let colors: Vec<String> = (0..256).map(|_| "rgb(0,0,0)".into()).collect();
    fs::write(
        &palette,
        serde_json::to_vec(&json!({"indexed":colors})).unwrap(),
    )
    .unwrap();
    let output = run(&[
        "object-set-color",
        "--root",
        root.to_str().unwrap(),
        "--palette",
        palette.to_str().unwrap(),
    ]);
    assert!(output.status.success());
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["candidates"].as_array().unwrap().len(), 0);
    assert!(result["skipped"][0]["reason"]
        .as_str()
        .unwrap()
        .contains("nonconstant"));
}

#[test]
fn color_rejects_changed_palette_before_any_write() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Sources");
    fs::create_dir(&root).unwrap();
    let method = root.join("method.4dm");
    let original = "_O_OBJECT SET COLOR(<>button; -3)\n";
    fs::write(&method, original).unwrap();
    let palette = tmp.path().join("colors.json");
    let mut colors: Vec<String> = (0..256).map(|_| "rgb(0,0,0)".into()).collect();
    fs::write(
        &palette,
        serde_json::to_vec(&json!({"indexed":colors})).unwrap(),
    )
    .unwrap();
    let root_arg = root.to_str().unwrap();
    let palette_arg = palette.to_str().unwrap();
    let output = run(&[
        "object-set-color",
        "--root",
        root_arg,
        "--palette",
        palette_arg,
    ]);
    let mut plan: Value = serde_json::from_slice(&output.stdout).unwrap();
    plan["candidates"][0]["approved"] = json!(true);
    let reviewed = tmp.path().join("reviewed.json");
    fs::write(&reviewed, serde_json::to_vec(&plan).unwrap()).unwrap();
    colors[3] = "rgb(255,0,0)".into();
    fs::write(
        &palette,
        serde_json::to_vec(&json!({"indexed":colors})).unwrap(),
    )
    .unwrap();
    let result = run(&[
        "object-set-color",
        "--root",
        root_arg,
        "--palette",
        palette_arg,
        "--apply-reviewed",
        reviewed.to_str().unwrap(),
        "--confirm-isolated-copy",
    ]);
    assert!(!result.status.success());
    assert_eq!(fs::read_to_string(method).unwrap(), original);
}

#[test]
fn highlight_conflicting_existing_asset_does_not_change_form() {
    let tmp = tempfile::tempdir().unwrap();
    let database = tmp.path().join("Example.4dbase");
    let root = database.join("Project/Sources");
    let form = root.join("Forms/test_highlight_button/form.4DForm");
    fs::create_dir_all(form.parent().unwrap()).unwrap();
    fs::write(&form, include_bytes!("fixtures/highlight-button.4DForm")).unwrap();
    let asset = database.join("Resources/Images/library/highlight-button.svg");
    fs::create_dir_all(asset.parent().unwrap()).unwrap();
    fs::write(&asset, "<svg/>").unwrap();
    let log = tmp.path().join("log.json");
    fs::write(&log, serde_json::to_vec(&json!({"messages":[{"form":"test_highlight_button","object":"bCancel",
        "message":"Highlight buttons are unsupported and converted as invisible buttons. You may consider using 3D buttons instead."}]})).unwrap()).unwrap();
    let output = run(&[
        "highlight-button",
        "--root",
        root.to_str().unwrap(),
        "--log",
        log.to_str().unwrap(),
        "--apply",
        "--confirm-isolated-copy",
    ]);
    assert!(!output.status.success());
    assert_eq!(
        fs::read(form).unwrap(),
        include_bytes!("fixtures/highlight-button.4DForm")
    );
    assert_eq!(fs::read_to_string(asset).unwrap(), "<svg/>");
}
