//! Two devices and the real server (`things3-clone/desktop/cmd/ysync-server`),
//! run here on a port of its own with nothing kept. Needs Go and the older
//! app beside this one, so it is only run when asked:
//! `cargo test -p tally-core --test server -- --ignored`.

use std::net::TcpListener;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_io::block_on;
use serde_json::json;
use tally_core::Library;
use tally_core::net::{Http, listen};
use tally_core::sync::*;

struct Server {
    run: Child,
    url: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        _ = self.run.kill();
        _ = self.run.wait();
    }
}

fn server() -> Server {
    let program = std::env::temp_dir().join(format!("tally-server-{}", std::process::id()));
    let built = Command::new("go").args(["build", "-o"]).arg(&program).arg("./cmd/ysync-server").current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../things3-clone/desktop")).status().unwrap();
    assert!(built.success());
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let run = Command::new(&program).args(["-smtp", "", "-addr", &format!("127.0.0.1:{port}")]).stderr(Stdio::null()).spawn().unwrap();
    let server = Server { run, url: format!("127.0.0.1:{port}") };
    for _ in 0..100 {
        if std::net::TcpStream::connect(&server.url).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    std::fs::remove_file(&program).unwrap();
    server
}

struct Device {
    account: Account,
    library: Library,
}

impl Device {
    fn new(account: Account) -> Self {
        Device { account, library: Library::in_memory().unwrap() }
    }

    fn sync(&mut self, open: &[&str]) -> News {
        let out = self.library.outbox(&open.iter().map(|id| id.to_string()).collect::<Vec<_>>()).unwrap();
        let (inbox, done) = block_on(exchange(&Http::default(), &self.account, out));
        done.unwrap();
        self.library.take_in(inbox).unwrap()
    }

    fn titles(&self) -> Vec<String> {
        let mut titles: Vec<_> = self.library.state().tasks.iter().map(|t| t.title.clone()).collect();
        titles.sort();
        titles
    }
}

#[test]
#[ignore = "needs Go and things3-clone"]
fn two_people_and_the_server() {
    let server = server();
    let wire = Http::default();
    let url = &server.url;

    // Accounts.
    let ann = block_on(sign_in(&wire, url, "ann", "test-only-1", Some("ann@example.test"))).unwrap();
    assert_eq!((ann.profile.name(), ann.workspace.role, ann.profile.verified), ("ann", Role::Owner, false));
    let taken = block_on(sign_in(&wire, url, "Ann", "test-only-1", Some("a@example.test"))).unwrap_err();
    assert_eq!(taken.to_string(), "That username is taken.");
    let wrong = block_on(sign_in(&wire, url, "ann", "nope", None)).unwrap_err();
    assert_eq!(wrong.to_string(), "Wrong username or password.");
    let nowhere = block_on(sign_in(&wire, "127.0.0.1:1", "ann", "x", None)).unwrap_err();
    assert_eq!(nowhere.to_string(), "The server can’t be reached.");
    let bob = block_on(sign_in(&wire, url, "bob", "test-only-2", Some("bob@example.test"))).unwrap();
    assert_eq!(block_on(ann.set_password(&wire, "nope", "test-only-3")).unwrap_err().to_string(), "The current password is wrong.");
    block_on(ann.set_password(&wire, "test-only-1", "test-only-3")).unwrap();
    assert_eq!(block_on(ann.set_profile(&wire, "Ann A.", "ann@example.test")).unwrap().name(), "Ann A.");
    block_on(forgot(&wire, url, "nobody")).unwrap();
    assert!(block_on(ann.verify(&wire, "https://x.test/?verify=nope")).is_err());

    // Ann's to-dos here go with her, notes and all, to her other device.
    let mut before = Library::in_memory().unwrap();
    before.add_samples("2026-12-26").unwrap();
    let mut mac = Device::new(ann.clone());
    mac.library.bring(&before).unwrap();
    assert!(!mac.library.all_sent().unwrap());
    mac.sync(&[]);
    assert!(mac.library.all_sent().unwrap());
    let mut again = Device::new(block_on(sign_in(&wire, url, "ann", "test-only-3", None)).unwrap());
    assert_eq!(again.account.workspace.id, ann.workspace.id);
    assert!(again.sync(&[]).tasks);
    assert_eq!(again.library.state().tasks.len(), before.state().tasks.len());
    assert_eq!((again.titles(), again.library.state().projects.len()), (mac.titles(), before.state().projects.len()));
    let noted = before.state().tasks.iter().find(|t| before.has_note(&t.id)).unwrap().id.clone();
    assert!(!again.library.has_note(&noted));
    assert!(again.sync(&[&noted]).notes);
    assert_eq!(again.library.note(&noted).unwrap(), before.note(&noted).unwrap());
    // Nothing comes of asking again, not even one's own changes.
    assert_eq!((mac.sync(&[]), again.sync(&[&noted])), (News::default(), News::default()));

    // A team: Ann invites Bob to change things.
    let team = block_on(ann.create_workspace(&wire, "Team")).unwrap();
    let (mut ann, mut bob) = (ann, bob);
    block_on(ann.enter(&wire, &team)).unwrap();
    let invite = block_on(ann.invite(&wire, Role::Editor, "")).unwrap();
    assert_eq!(block_on(ann.invites(&wire)).unwrap().len(), 1);
    let joined = block_on(bob.join(&wire, &invite.url)).unwrap();
    assert_eq!((joined.name.as_str(), joined.role), ("Team", Role::Editor));
    block_on(bob.enter(&wire, &joined)).unwrap();
    block_on(ann.revoke(&wire, &invite.code)).unwrap();
    assert!(block_on(ann.invites(&wire)).unwrap().is_empty());
    assert_eq!(block_on(ann.members(&wire)).unwrap().len(), 2);

    // Bob hears Ann as she works.
    let (say, said) = futures_channel::mpsc::unbounded();
    let (tell, heard) = channel();
    let (tell, stream) = (Arc::new(Mutex::new(tell)), bob.stream("shared"));
    let line = std::thread::spawn(move || block_on(listen(stream, said, move |h| tell.lock().unwrap().send(h).unwrap())));
    let hear = || heard.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(hear(), Heard::Open);
    let (ann_say, ann_said) = futures_channel::mpsc::unbounded();
    let stream = ann.stream("shared");
    let ann_line = std::thread::spawn(move || block_on(listen(stream, ann_said, |_| {})));
    let here = ann.presence(Some("t1"), Some(3));
    ann_say.unbounded_send(say_here(&here)).unwrap();
    let Heard::Here(from, presence) = hear() else { panic!("not Ann") };
    assert_eq!(presence, here);
    ann_say.unbounded_send(say_added(&here, "t1")).unwrap();
    assert!(matches!(hear(), Heard::Added { task, .. } if task == "t1"));

    let (mut ann, mut bob) = (Device::new(ann), Device::new(bob));
    let id = ann.library.add_task(|t| t.title = "Book the hall".into()).unwrap();
    ann.library.set_note(&id, "Seats for ten").unwrap();
    ann.sync(&[]);
    assert_eq!(hear(), Heard::Changed);
    drop(ann_say);
    ann_line.join().unwrap();
    assert_eq!(hear(), Heard::Left(from));
    drop(say);
    line.join().unwrap();

    // Both write at once, in one to-do and in its notes, and both stay.
    bob.sync(&[&id]);
    assert_eq!(bob.library.note(&id).unwrap(), "Seats for ten");
    let base = bob.library.note_base(&id).unwrap();
    ann.library.edit_task(&id, |t| t.title = "Book the big hall".into()).unwrap();
    ann.library.set_note(&id, "Seats for ten, by Friday").unwrap();
    bob.library.edit_task(&id, |t| t.deadline = Some("2027-01-04".into())).unwrap();
    ann.sync(&[&id]);
    bob.sync(&[&id]);
    assert_eq!(bob.library.edit_note(&id, &base, "Chairs! Seats for ten").unwrap(), "Chairs! Seats for ten, by Friday");
    bob.sync(&[&id]);
    ann.sync(&[&id]);
    for device in [&ann, &bob] {
        let task = device.library.task(&id).unwrap();
        assert_eq!((task.title.as_str(), task.deadline.as_deref(), device.library.note(&id).unwrap().as_str()), ("Book the big hall", Some("2027-01-04"), "Chairs! Seats for ten, by Friday"));
    }

    // Settings are each person's own, in every workspace of theirs.
    ann.library.store.set_shared_setting("showCompleted", &json!(false)).unwrap();
    ann.sync(&[]);
    assert!(mac.sync(&[]).settings);
    assert_eq!(mac.library.store.shared_settings().unwrap()["showCompleted"], false);
    assert!(!bob.sync(&[]).settings);

    // Made a viewer, Bob still sees; what he changes stays with him.
    block_on(ann.account.set_role(&wire, &bob.account.profile.user_id, Role::Viewer)).unwrap();
    let team = bob.account.workspace.clone();
    block_on(bob.account.enter(&wire, &team)).unwrap();
    assert_eq!(bob.account.workspace.role, Role::Viewer);
    bob.library.edit_task(&id, |t| t.title = "Mine".into()).unwrap();
    bob.sync(&[]);
    assert!(!ann.sync(&[]).tasks);

    // Taken out, his token is no good.
    block_on(ann.account.remove(&wire, &bob.account.profile.user_id)).unwrap();
    let (_, done) = block_on(exchange(&wire, &bob.account, bob.library.outbox(&[]).unwrap()));
    assert_eq!(done, Err(Trouble::SignedOut));
    assert_eq!(block_on(bob.account.workspaces(&wire)).unwrap().len(), 1);
    block_on(ann.account.rename_workspace(&wire, "Crew")).unwrap();
    assert!(block_on(ann.account.workspaces(&wire)).unwrap().iter().any(|w| w.name == "Crew"));
    block_on(ann.account.delete_workspace(&wire)).unwrap();
    assert_eq!(block_on(ann.account.workspaces(&wire)).unwrap().len(), 1);
}
