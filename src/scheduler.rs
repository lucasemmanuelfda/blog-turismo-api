use std::time::Duration;

use tokio::task::JoinHandle;
use tokio_util_cancel::CancellationToken;

use crate::{crud, db::DbPool, timeutil::utcnow};

/// Minimal cancellation signal so we don't need an extra `tokio-util` dependency.
mod tokio_util_cancel {
    use tokio::sync::watch;

    #[derive(Clone)]
    pub struct CancellationToken {
        tx: watch::Sender<bool>,
        rx: watch::Receiver<bool>,
    }

    impl CancellationToken {
        pub fn new() -> Self {
            let (tx, rx) = watch::channel(false);
            Self { tx, rx }
        }

        pub fn cancel(&self) {
            let _ = self.tx.send(true);
        }

        pub async fn cancelled(&mut self) {
            while !*self.rx.borrow() {
                if self.rx.changed().await.is_err() {
                    break;
                }
            }
        }
    }
}

pub struct SchedulerHandle {
    cancel: CancellationToken,
    task: JoinHandle<()>,
}

impl SchedulerHandle {
    pub async fn stop(self) {
        self.cancel.cancel();
        let _ = self.task.await;
    }
}

pub fn start(pool: DbPool, interval_minutes: u64) -> SchedulerHandle {
    let mins = interval_minutes.max(1);
    let cancel = CancellationToken::new();
    let mut rx = cancel.clone();

    tracing::info!(interval_minutes = mins, "Agendador iniciado");

    let task = tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(mins * 60));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        // Skip immediate startup tick to match APScheduler interval trigger behavior.
        ticker.tick().await;

        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    match crud::publish_due_posts(&pool, utcnow()).await {
                        Ok(count) if count > 0 => {
                            tracing::info!(count, "Publicados posts agendados");
                        }
                        Ok(_) => {}
                        Err(e) => {
                            tracing::error!(error = %e, "Erro no job de publicação agendada");
                        }
                    }
                }
                _ = rx.cancelled() => {
                    tracing::info!("Agendador encerrado");
                    break;
                }
            }
        }
    });

    SchedulerHandle { cancel, task }
}
