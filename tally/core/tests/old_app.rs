//! What the older app's own engine wrote to disk, brought in. Needs Go and
//! things3-clone: `cargo test -p tally-core --test old_app -- --ignored`.

use std::path::Path;
use std::process::Command;

use tally_core::{Library, Status};

const GO: &str = r##"package main

import (
	"os"

	"things3-clone-desktop/core/coordinator"
)

func must(err error) {
	if err != nil {
		panic(err)
	}
}

func main() {
	c, err := coordinator.Open(os.Args[1])
	must(err)
	must(c.SaveSnapshot(`{
		"areas":[{"id":"a1","name":"Home","color":"#1f9d55"}],
		"projects":[{"id":"p1","name":"Garden","areaId":"a1","color":"#2b6fff"}],
		"headings":[{"id":"h1","title":"Spring","projectId":"p1"}],
		"tags":["Errand"],
		"tasks":[
			{"id":"t1","title":"Buy seeds","projectId":"p1","headingId":"h1","tags":["Errand"],"status":"open","when":"2026-12-28","notes":"Zinnia 🎒 & more"},
			{"id":"t2","title":"Rake","projectId":"p1","status":"completed","completed":true,"notes":""},
			{"id":"t3","title":"Gone","status":"trashed","notes":""}],
		"customViews":[{"id":"v1","name":"Soon","icon":"star","color":"#2b6fff","query":{}}],
		"settings":{"showCompleted":false,"dayStartHour":6}}`))
	// Left without closing, as an app that is running or was stopped.
	os.Exit(0)
}
"##;

#[test]
#[ignore = "needs Go and things3-clone"]
fn what_the_older_app_kept_is_brought() {
    let go_module = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../things3-clone/desktop");
    let dir = std::env::temp_dir().join(format!("tally-old-{}", std::process::id()));
    let folder = dir.join("ThingsClone");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.go"), GO).unwrap();
    let run = Command::new("go").arg("run").arg(dir.join("main.go")).arg(&folder).current_dir(go_module).output().unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    let files = || {
        let mut all: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|f| f.unwrap().path()).map(|p| (p.clone(), std::fs::read(p).unwrap())).collect();
        all.sort();
        all
    };
    let before = files();

    let mut library = Library::in_memory().unwrap();
    library.add_samples("2026-12-26").unwrap();
    let samples = library.state().tasks.len();
    let brought = library.bring_old(&folder).unwrap();
    assert!(files() == before, "the older app's folder is only read");
    assert_eq!((brought.tasks, brought.projects, brought.notes), (2, 1, 1));
    assert_eq!((&brought.settings["showCompleted"], &brought.settings["dayStartHour"]), (&false.into(), &6.into()));

    let seeds = library.task("t1").unwrap();
    assert_eq!((seeds.title.as_str(), seeds.project_id.as_deref(), seeds.heading_id.as_deref(), seeds.when.as_deref()), ("Buy seeds", Some("p1"), Some("h1"), Some("2026-12-28")));
    assert_eq!(seeds.tags, ["Errand"]);
    assert_eq!(library.note("t1").unwrap(), "Zinnia 🎒 & more");
    assert_eq!((library.task("t2").unwrap().status, library.task("t3").unwrap().status), (Status::Completed, Status::Trashed));
    assert_eq!((library.project("p1").unwrap().area_id.as_deref(), library.area("a1").unwrap().name.as_str()), (Some("a1"), "Home"));
    assert!(library.view("v1").is_some() && library.has_note("t1"));
    assert_eq!(library.state().tasks.len(), samples + 3);

    // Changed here since, and brought again: it stays as it was made here.
    library.edit_task("t1", |t| t.title = "Buy more seeds".into()).unwrap();
    library.set_note("t1", "Zinnia 🎒 & more, and dill").unwrap();
    library.bring_old(&folder).unwrap();
    assert_eq!((library.task("t1").unwrap().title.as_str(), library.note("t1").unwrap().as_str()), ("Buy more seeds", "Zinnia 🎒 & more, and dill"));
    assert_eq!(library.state().tasks.len(), samples + 3);
    std::fs::remove_dir_all(&dir).unwrap();
}
