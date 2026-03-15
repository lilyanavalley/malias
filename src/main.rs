
use anyhow;
use matrix_sdk::{
    Client, config::SyncSettings,
    ruma::{user_id, events::room::message::SyncRoomMessageEvent},
};
use tokio;
use tracing_subscriber;


#[tokio::main]
async fn main() -> anyhow::Result<()> {

    tracing_subscriber::fmt::init();

    let test_user = user_id!("@alias:264e.org");
    let client = Client::builder().server_name(test_user.server_name()).build().await?;

    client.matrix_auth().login_username(test_user.localpart(), "sC9U4U7ZTTza6QmVuxhqeUZN0").send().await?;

    client.add_event_handler(|ev: SyncRoomMessageEvent| async move {

        
        
    });

    client.sync(SyncSettings::default()).await?;

    Ok(())
}
