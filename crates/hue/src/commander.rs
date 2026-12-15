//! Sends commands in the background at the bridge's pace ([`crate::throttle`]).

use std::sync::Arc;
use std::time::Instant;

use serde_json::Value;
use tokio::sync::mpsc;

use crate::client::Bridge;
use crate::error::Error;
use crate::throttle::{Target, Throttle};

/// A queue of commands to one bridge, sent by a background task.
#[derive(Debug, Clone)]
pub struct Commander {
    tx: mpsc::UnboundedSender<(Target, Value)>,
}

impl Commander {
    /// Starts the task on the current Tokio runtime. `failed` hears of each command the
    /// bridge refused or could not receive.
    pub fn spawn(
        bridge: Arc<Bridge>,
        failed: impl Fn(Target, Error) + Send + Sync + 'static,
    ) -> Self {
        let (tx, mut rx) = mpsc::unbounded_channel::<(Target, Value)>();
        let failed = Arc::new(failed);
        tokio::spawn(async move {
            let mut throttle = Throttle::default();
            let send = |target: Target, body: Value| {
                let bridge = bridge.clone();
                let failed = failed.clone();
                tokio::spawn(async move {
                    if let Err(e) = bridge.put(&target.0, &target.1, &body).await {
                        failed(target, e);
                    }
                });
            };
            loop {
                let wake = throttle.next_due();
                tokio::select! {
                    msg = rx.recv() => match msg {
                        Some((target, body)) => {
                            if let Some(body) = throttle.offer(target.clone(), body, Instant::now()) {
                                send(target, body);
                            }
                        }
                        None => break,
                    },
                    _ = async {
                        match wake {
                            Some(t) => tokio::time::sleep_until(t.into()).await,
                            None => std::future::pending().await,
                        }
                    } => {
                        for (target, body) in throttle.due(Instant::now()) {
                            send(target, body);
                        }
                    }
                }
            }
        });
        Self { tx }
    }

    /// Queues a change of a resource (only what changes).
    pub fn send(&self, rtype: &str, id: &str, body: Value) {
        let _ = self.tx.send(((rtype.to_owned(), id.to_owned()), body));
    }
}
