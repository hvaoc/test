//! The Go engine and this one on the same data: each reads what the other
//! wrote, and both spell every operation alike. Needs Go and the older app
//! beside this one, so it is only run when asked:
//! `cargo test -p tally-core --test go_engine -- --ignored`.

use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};
use tally_core::record::{Op, Store};
use tally_core::{Library, Task};

const GO: &str = r#"package main

import (
	"encoding/base64"
	"encoding/json"
	"fmt"
	"os"

	"things3-clone-desktop/core/record"
	"things3-clone-desktop/core/ydoc"
)

func must(err error) {
	if err != nil {
		panic(err)
	}
}

type exchange struct {
	Ops      []record.Op `json:"ops"`
	State    json.RawMessage `json:"state"`
	Note     string `json:"note"`
	NoteText string `json:"noteText"`
	Settings string `json:"settings"`
	SettingsMap map[string]any `json:"settingsMap"`
}

func main() {
	var in exchange
	b, err := os.ReadFile(os.Args[1])
	must(err)
	must(json.Unmarshal(b, &in))

	// What Rust wrote, read here.
	s, err := record.Open(":memory:")
	must(err)
	must(s.ApplyRemote(in.Ops))
	state, err := s.Materialize()
	must(err)
	e := ydoc.New()
	note, _ := base64.StdEncoding.DecodeString(in.Note)
	must(e.ApplyUpdate(ydoc.NoteScope("t"), note))
	settings, _ := base64.StdEncoding.DecodeString(in.Settings)
	must(e.ApplyUpdate(ydoc.ScopeSettings, settings))
	out := exchange{State: json.RawMessage(state), NoteText: e.NoteText("t"), SettingsMap: e.Settings()}

	// The same to-dos written here, and the note and settings edited on.
	own, err := record.Open(":memory:")
	must(err)
	must(own.ApplyLocalSnapshot(state))
	pending, err := own.PendingOps(1000000)
	must(err)
	for _, p := range pending {
		out.Ops = append(out.Ops, p.Op)
	}
	must(e.ApplyLocalSnapshotAux(`{"tasks":[{"id":"t","notes":"Pack the 🎒 today, says Go"}],"settings":{"showCompleted":true,"dayStartHour":6,"smartListOrder":["today"]}}`))
	u, err := e.EncodeAll(ydoc.NoteScope("t"))
	must(err)
	out.Note = base64.StdEncoding.EncodeToString(u)
	u, err = e.EncodeAll(ydoc.ScopeSettings)
	must(err)
	out.Settings = base64.StdEncoding.EncodeToString(u)
	b, err = json.Marshal(out)
	must(err)
	fmt.Print(string(b))
}
"#;

#[test]
#[ignore = "needs Go and things3-clone"]
fn go_and_rust_read_each_other() {
    let go_module = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../things3-clone/desktop");
    let dir = std::env::temp_dir().join(format!("tally-go-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    let mut library = Library::in_memory().unwrap();
    library.add_samples("2026-12-26").unwrap();
    let odd = "Ünïcode \"quotes\" <b>&\u{2028} 👩‍👩‍👧\ttab \\";
    let fraction = library.add_task(|t| (t.title, t.order) = (odd.into(), Some(1719900000000.0625))).unwrap();
    library.set_note("t", "Pack the 🎒").unwrap();
    library.store.set_shared_setting("showCompleted", &json!(false)).unwrap();
    let ops: Vec<Op> = library.store.pending(1_000_000).unwrap().into_iter().map(|(_, op)| op).collect();
    let sent = json!({
        "ops": ops,
        "note": base64(&library.store.doc_since("note:t", &[]).unwrap()),
        "settings": base64(&library.store.doc_since("settings", &[]).unwrap()),
    });
    let (program, input) = (dir.join("main.go"), dir.join("in.json"));
    std::fs::write(&program, GO).unwrap();
    std::fs::write(&input, sent.to_string()).unwrap();
    let run = Command::new("go").arg("run").arg(&program).arg(&input).current_dir(go_module).output().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    let back: Value = serde_json::from_slice(&run.stdout).unwrap();

    // Go read every to-do as it is here.
    let tasks: Vec<Task> = serde_json::from_value(back["state"]["tasks"].clone()).unwrap();
    assert_eq!(tasks.len(), library.state().tasks.len());
    for task in &tasks {
        let (mut theirs, mut ours) = (task.clone(), library.task(&task.id).unwrap().clone());
        // Go adds the notes' place and this engine's rank is a field of its own.
        theirs.other.clear();
        ours.other.clear();
        theirs.tags.sort();
        ours.tags.sort();
        assert_eq!(theirs, ours);
    }
    assert_eq!(library.task(&fraction).unwrap().title, odd);
    assert_eq!((back["noteText"].as_str(), &back["settingsMap"]["showCompleted"]), (Some("Pack the 🎒"), &json!(false)));

    // Both spell each value the same: the to-dos Go wrote down give this
    // engine nothing to change.
    let theirs: Vec<Op> = serde_json::from_value(back["ops"].clone()).unwrap();
    let mut from_go = Store::in_memory().unwrap();
    from_go.apply_remote(&theirs).unwrap();
    assert!(!from_go.put_all(&library.state().tasks).unwrap());
    assert!(!from_go.put_all(&library.state().projects).unwrap());

    // And the documents Go edited come back.
    library.store.doc_merge("note:t", &unbase64(back["note"].as_str().unwrap())).unwrap();
    library.store.doc_merge("settings", &unbase64(back["settings"].as_str().unwrap())).unwrap();
    assert_eq!(library.note("t").unwrap(), "Pack the 🎒 today, says Go");
    assert_eq!(Value::Object(library.store.shared_settings().unwrap()), json!({"showCompleted": true, "dayStartHour": 6, "smartListOrder": ["today"]}));
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().fold(0u32, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - chunk.len()));
        for i in 0..4 {
            out.push(if i <= chunk.len() { ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

fn unbase64(text: &str) -> Vec<u8> {
    let digits: Vec<u32> = text.bytes().filter_map(|c| ALPHABET.iter().position(|a| *a == c)).map(|d| d as u32).collect();
    let mut out = Vec::new();
    for chunk in digits.chunks(4) {
        let n = chunk.iter().fold(0, |n, d| n << 6 | d) << (6 * (4 - chunk.len()));
        out.extend(&n.to_be_bytes()[1..chunk.len()]);
    }
    out
}
