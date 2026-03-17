use anyhow::{Context, bail};
use matrix_sdk::ruma::OwnedUserId;
use tracing_subscriber::{EnvFilter, fmt};

pub struct AppConfig {
    pub bot_user_id: OwnedUserId,
    pub bot_password: String,
    pub db_path: String,
}

impl AppConfig {
    pub fn from_env() -> anyhow::Result<Self> {
        // Load .env for local development; process env vars still take precedence.
        let _ = dotenvy::dotenv();

        let bot_user_id = std::env::var("MATRIX_BOT_USER_ID")
            .context("Missing required env var MATRIX_BOT_USER_ID")?
            .parse::<OwnedUserId>()
            .context("MATRIX_BOT_USER_ID is not a valid Matrix user ID")?;

        let bot_password = std::env::var("MATRIX_BOT_PASSWORD")
            .context("Missing required env var MATRIX_BOT_PASSWORD")?;

        if bot_password.is_empty() {
            bail!("MATRIX_BOT_PASSWORD cannot be empty");
        }

        let db_path = std::env::var("ALIAS_BOT_DB_PATH").unwrap_or_else(|_| "aliases.db".to_string());

        Ok(Self {
            bot_user_id,
            bot_password,
            db_path,
        })
    }
}

pub fn init_tracing() {
    let env_filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));

    fmt()
        .with_env_filter(env_filter)
        .with_target(true)
        .compact()
        .init();
}
