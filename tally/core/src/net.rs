//! How calls to the server travel from a computer or a phone.

use std::sync::Once;
use std::time::Duration;

use async_io::Timer;
use async_tungstenite::tungstenite::Message;
use futures_channel::mpsc::UnboundedReceiver;
use futures_util::{FutureExt, StreamExt as _, select};
use serde_json::Value;

use crate::sync::{Answer, Call, Heard, Wire};

/// Calls over HTTP. Each holds the thread it is on until it is answered, so
/// they are for one in the background.
#[derive(Clone)]
pub struct Http(ureq::Agent);

/// The first copy of a big workspace.
const MOST: u64 = 512 * 1024 * 1024;

fn encryption() {
    static ONCE: Once = Once::new();
    // Not aws-lc, which every phone and computer would need a C build of.
    #[allow(deprecated)]
    ONCE.call_once(|| _ = rustls::crypto::ring::default_provider().install_default());
}

impl Default for Http {
    fn default() -> Self {
        encryption();
        let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
        // No redirects: a token is for the server it was given for.
        let config = ureq::Agent::config_builder().http_status_as_error(false).max_redirects(0).timeout_connect(Some(Duration::from_secs(10))).timeout_global(Some(Duration::from_secs(60))).user_agent("Tally").tls_config(tls).build();
        Http(config.into())
    }
}

impl Wire for Http {
    async fn send(&self, call: Call) -> Result<Answer, String> {
        let bearer = call.token.map(|token| format!("Bearer {token}"));
        let answer = match call.body {
            Some(body) => {
                let request = self.0.post(&call.url);
                let request = if let Some(bearer) = &bearer { request.header("Authorization", bearer) } else { request };
                request.send_json(body)
            }
            None => {
                let request = self.0.get(&call.url);
                let request = if let Some(bearer) = &bearer { request.header("Authorization", bearer) } else { request };
                request.call()
            }
        };
        let mut answer = answer.map_err(|e| e.to_string())?;
        let body = answer.body_mut().with_config().limit(MOST).read_to_vec().map_err(|e| e.to_string())?;
        Ok(Answer { status: answer.status().as_u16(), body: serde_json::from_slice(&body).unwrap_or(Value::Null) })
    }
}

/// How often a quiet line is tried, and how long it may then stay quiet.
const TRY: Duration = Duration::from_secs(30);

/// Hear what the server says at `url`, and tell it what comes in `say`. The
/// line is made again whenever it is lost, and the last word on where one is
/// said again on it. Goes on until it is dropped or `say` has ended.
pub async fn listen(url: String, mut say: UnboundedReceiver<Value>, heard: impl Fn(Heard)) {
    encryption();
    let mut here: Option<Value> = None;
    let mut wait = 1;
    loop {
        match async_tungstenite::smol::connect_async(&url).await {
            Ok((mut line, _)) => {
                wait = 1;
                heard(Heard::Open);
                if let Some(here) = &here {
                    _ = line.send(Message::text(here.to_string())).await;
                }
                let mut quiet = false;
                loop {
                    select! {
                        said = line.next().fuse() => match said {
                            Some(Ok(message)) => {
                                quiet = false;
                                if let Message::Text(text) = message && let Some(said) = Heard::read(&text) {
                                    heard(said);
                                }
                            }
                            _ => break,
                        },
                        word = say.next() => {
                            let Some(word) = word else { return };
                            let sent = line.send(Message::text(word.to_string())).await;
                            if word["type"] == "presence" {
                                here = Some(word);
                            }
                            if sent.is_err() {
                                break;
                            }
                        }
                        _ = FutureExt::fuse(Timer::after(TRY)) => {
                            // Nothing, not even an answer to the last try.
                            if quiet || line.send(Message::Ping(Default::default())).await.is_err() {
                                break;
                            }
                            quiet = true;
                        }
                    }
                }
                heard(Heard::Lost);
            }
            // Never the address: the token is in it.
            Err(error) => log::debug!("tally: no line to the server: {error}"),
        }
        Timer::after(Duration::from_secs(wait)).await;
        wait = (wait * 2).min(60);
    }
}
