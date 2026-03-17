

use anyhow::Context;
use matrix_sdk::{
    Client,
    RoomState,
    config::SyncSettings,
    room::Room,
    ruma::{
        OwnedUserId,
        events::room::member::StrippedRoomMemberEvent,
        events::room::message::{
            MessageType, RoomMessageEventContent, SyncRoomMessageEvent,
        },
    },
};
use tracing::{info, warn};

mod config;
use config::AppConfig;
mod database;
use database::*;


// ---------------------------------------------------------------------------
// Command handling
// ---------------------------------------------------------------------------

/// Parse the body of a message into an alias command, if it is one.
#[derive(Debug)]
enum AliasCommand<'a> {
    Register(&'a str),
    Use(&'a str),
    None,
    Delete(&'a str),
    List,
    Help,
}

fn parse_command(body: &str) -> Option<AliasCommand<'_>> {
    info!("Parsing command: {}", body);
    let body = body.trim();
    if !body.starts_with("!alias") {
        return None;
    }
    let rest = body["!alias".len()..].trim();
    let mut parts = rest.splitn(2, char::is_whitespace);
    match parts.next() {
        Some("register") => {
            let name = parts.next()?.trim();
            if name.is_empty() { return None; }
            Some(AliasCommand::Register(name))
        }
        Some("use") => {
            let name = parts.next()?.trim();
            if name.is_empty() { return None; }
            Some(AliasCommand::Use(name))
        }
        Some("none") => Some(AliasCommand::None),
        Some("delete") | Some("remove") => {
            let name = parts.next()?.trim();
            if name.is_empty() { return None; }
            Some(AliasCommand::Delete(name))
        }
        Some("list") => Some(AliasCommand::List),
        Some("help") | None | Some("") => Some(AliasCommand::Help),
        _ => Some(AliasCommand::Help),
    }
}

const HELP_TEXT: &str = "\
**Alias Bot Commands**
- `!alias register <name>` — register a new alias
- `!alias use <name>` — activate an alias (your messages will be reposted as it)
- `!alias none` — deactivate your alias
- `!alias list` — list all your registered aliases
- `!alias delete <name>` — remove a registered alias
- `!alias help` — show this message

**Add Me To A Group**
1. Invite this bot account to your room.
2. Give it permission to redact events if you want the original sender message hidden.
3. In that room, each user runs `!alias register <name>` and then `!alias use <name>`.";

const ONBOARDING_TEXT: &str = "\
Hi, I am Alias Bot.

If this is a DM, you can test with:
- `!alias register Ghost`
- `!alias use Ghost`

To enable aliases in a group room:
1. Invite this bot account into the room.
2. Ensure the bot can send messages.
3. Optional but recommended: allow the bot to redact events for clean alias replacement.
4. Each person registers and activates an alias using `!alias register <name>` then `!alias use <name>`.

Use `!alias help` any time for command help.";

// ---------------------------------------------------------------------------
// Event handler
// ---------------------------------------------------------------------------

async fn handle_message(
    ev: SyncRoomMessageEvent,
    room: Room,
    client: Client,
    db: database::sqlite::Db,
) {
    // Only process fully-decrypted, non-redacted messages in joined rooms
    let ev = match ev.as_original() {
        Some(e) => e,
        None => return,
    };

    let MessageType::Text(text) = &ev.content.msgtype else { return };
    let body = text.body.as_str();
    let sender: OwnedUserId = ev.sender.clone();
    let event_id = ev.event_id.clone();

    // Ignore messages from ourselves to avoid infinite loops
    if client.user_id().map(|id| id == sender).unwrap_or(false) {
        info!("Ignoring message from self");
        return;
    }

    // --- Handle commands ---
    if let Some(cmd) = parse_command(body) {
        info!("Handling command: {:?}", cmd);
        let reply = match cmd {
            AliasCommand::Help => HELP_TEXT.to_string(),

            AliasCommand::Register(name) => {
                match db.register_alias(sender.as_str(), name).await {
                    Ok(()) => format!("✅ Alias **{}** registered.", name),
                    Err(e) => format!("❌ Error: {e}"),
                }
            }

            AliasCommand::Use(name) => {
                match db.alias_exists(sender.as_str(), name).await {
                    Ok(true) => {
                        match db.set_active_alias(sender.as_str(), Some(name)).await {
                            Ok(()) => format!("✅ Active alias set to **{}**.", name),
                            Err(e) => format!("❌ Error: {e}"),
                        }
                    }
                    Ok(false) => format!(
                        "❌ You don't have an alias called **{}**. Use `!alias register {}` first.",
                        name, name
                    ),
                    Err(e) => format!("❌ Error: {e}"),
                }
            }

            AliasCommand::None => {
                match db.set_active_alias(sender.as_str(), None).await {
                    Ok(()) => "✅ Alias deactivated. Messages will be sent as yourself.".to_string(),
                    Err(e) => format!("❌ Error: {e}"),
                }
            }

            AliasCommand::Delete(name) => {
                match db.delete_alias(sender.as_str(), name).await {
                    Ok(true) => format!("✅ Alias **{}** deleted.", name),
                    Ok(false) => format!("❌ You don't have an alias called **{}**.", name),
                    Err(e) => format!("❌ Error: {e}"),
                }
            }

            AliasCommand::List => {
                match db.list_aliases(sender.as_str()).await {
                    Ok(names) if names.is_empty() => {
                        "You have no registered aliases. Use `!alias register <name>` to add one.".to_string()
                    }
                    Ok(names) => {
                        let active = db.get_active_alias(sender.as_str()).await.ok().flatten();
                        let list = names
                            .iter()
                            .map(|n| {
                                if active.as_deref() == Some(n.as_str()) {
                                    format!("- **{}** *(active)*", n)
                                } else {
                                    format!("- {}", n)
                                }
                            })
                            .collect::<Vec<_>>()
                            .join("\n");
                        format!("**Your aliases:**\n{}", list)
                    }
                    Err(e) => format!("❌ Error: {e}"),
                }
            }
        };

        if let Err(e) = room
            .send(RoomMessageEventContent::text_markdown(reply))
            .await
        {
            tracing::error!("Failed to send command reply: {e}");
        }
        return;
    }

    // --- Repost non-command messages under active alias ---
    let alias = match db.get_active_alias(sender.as_str()).await {
        Ok(Some(a)) => a,
        Ok(None) => return,
        Err(e) => {
            tracing::error!("DB error looking up alias: {e}");
            return;
        }
    };

    // Redact the original message, then repost with alias prefix.
    // Best-effort: if we lack the power level to redact, we still repost.
    if let Err(e) = room.redact(&event_id, None, None).await {
        tracing::warn!("Could not redact original message: {e}");
    }

    let reposted = format!("[{}] {}", alias, body);
    if let Err(e) = room
        .send(RoomMessageEventContent::text_plain(reposted))
        .await
    {
        tracing::error!("Failed to repost aliased message: {e}");
    }
}

async fn handle_invite(
    ev: StrippedRoomMemberEvent,
    room: Room,
    client: Client,
) {
    // Only react when this specific bot user is invited.
    let Some(my_user_id) = client.user_id() else {
        warn!("Received invite event before client user id became available");
        return;
    };

    if ev.state_key != my_user_id {
        return;
    }

    if room.state() != RoomState::Invited {
        return;
    }

    let room_id = room.room_id().to_owned();

    info!("Invited to room {room_id}, attempting to join");
    if let Err(e) = room.join().await {
        warn!("Failed to join invited room {room_id}: {e}");
        return;
    }

    info!("Joined room {room_id}");
    if let Err(e) = room
        .send(RoomMessageEventContent::text_markdown(ONBOARDING_TEXT))
        .await
    {
        warn!("Failed sending onboarding message in {room_id}: {e}");
    }
}

// ---------------------------------------------------------------------------
// Main
// ---------------------------------------------------------------------------

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    config::init_tracing();

    let app_config = AppConfig::from_env().context("Failed to load configuration")?;

    let db = Db::open(&app_config.db_path).context("Failed to open database")?;

    let bot_user = app_config.bot_user_id;
    let client = Client::builder()
        .server_name(bot_user.server_name())
        .build()
        .await?;

    client
        .matrix_auth()
        .login_username(bot_user.localpart(), &app_config.bot_password)
        .send()
        .await?;

    tracing::info!("Logged in as {}", bot_user);

    client.add_event_handler({
        let db = db.clone();
        move |ev: SyncRoomMessageEvent, room: Room, client: Client| {
            info!("Event: {:?} in room {}", ev.event_type(), room.room_id());
            let db = db.clone();
            async move {
                tracing::info!("Command {:?} in {}", ev.event_type(), room.room_id());
                handle_message(ev, room, client, db).await;
            }
        }
    });

    client.add_event_handler(move |ev: StrippedRoomMemberEvent, room: Room, client: Client| async move {
        handle_invite(ev, room, client).await;
    });

    info!("Starting sync loop");
    client.sync(SyncSettings::default()).await?;

    Ok(())
}
