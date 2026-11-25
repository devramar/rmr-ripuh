//! Health policy used by deployment and manual rollback.

use crate::app::AppConfig;
use crate::deployment::engine::{HealthChecker, HealthResult};
use crate::error::{Result, RipuhError};
use std::thread;
use std::time::Duration;

#[derive(Default)]
pub struct HttpHealthChecker;

impl HealthChecker for HttpHealthChecker {
    fn check(&self, app: &AppConfig) -> Result<HealthResult> {
        let Some(config) = &app.health else {
            return Ok(HealthResult {
                healthy: true,
                message: "no health check configured".to_owned(),
            });
        };
        if config.kind != "http" {
            return Err(RipuhError::Validation(format!(
                "unsupported health-check type '{}'",
                config.kind
            )));
        }

        let client = reqwest::blocking::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(u64::from(config.timeout_seconds)))
            .build()
            .map_err(|e| RipuhError::Message(format!("failed to build HTTP health client: {e}")))?;

        let mut last = "health check did not execute".to_owned();
        for attempt in 1..=config.attempts {
            match client.get(&config.url).send() {
                Ok(response) if response.status().is_success() => {
                    return Ok(HealthResult {
                        healthy: true,
                        message: format!(
                            "HTTP {} on attempt {attempt}/{}",
                            response.status(),
                            config.attempts
                        ),
                    });
                }
                Ok(response) => {
                    last = format!(
                        "HTTP {} on attempt {attempt}/{}",
                        response.status(),
                        config.attempts
                    );
                }
                Err(error) => {
                    last = format!(
                        "request error on attempt {attempt}/{}: {error}",
                        config.attempts
                    );
                }
            }
            if attempt < config.attempts && config.delay_seconds > 0 {
                thread::sleep(Duration::from_secs(u64::from(config.delay_seconds)));
            }
        }
        Ok(HealthResult {
            healthy: false,
            message: last,
        })
    }
}
