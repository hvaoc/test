//! The real server, run here with nothing kept, for the tests that ask it.

use std::net::TcpListener;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

pub struct Server {
    run: Child,
    pub url: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        _ = self.run.kill();
        _ = self.run.wait();
    }
}

pub fn server() -> Server {
    let program = std::env::temp_dir().join(format!("tally-server-{}-{:?}", std::process::id(), std::time::Instant::now()).replace(|c: char| !c.is_ascii_alphanumeric(), "-"));
    let built = Command::new("go").args(["build", "-o"]).arg(&program).arg("./cmd/ysync-server").current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().map(|above| above.join("things3-clone/desktop")).find(|there| there.is_dir()).expect("the older app beside this one")).status().unwrap();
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
