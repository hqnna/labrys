//! Theseus state management system
use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::OnceCell;
use uuid::Uuid;

use crate::install::InstallJobSnapshot;

pub mod emit;

// Global event state
static EVENT_STATE: OnceCell<Arc<EventState>> = OnceCell::const_new();
pub struct EventState {
    /// Every event goes to this channel; the UI subscribes with [`EventState::subscribe`].
    sender: tokio::sync::broadcast::Sender<AppEvent>,
    pub loading_bars: DashMap<Uuid, LoadingBar>,
}

impl EventState {
    pub async fn init() -> crate::Result<Arc<Self>> {
        EVENT_STATE
            .get_or_try_init(|| async {
                let (sender, _) = tokio::sync::broadcast::channel(4096);
                Ok(Arc::new(Self {
                    sender,
                    loading_bars: DashMap::new(),
                }))
            })
            .await
            .cloned()
    }

    pub fn get() -> Arc<Self> {
        EVENT_STATE.get().cloned().expect("EventState is not initialized")
    }

    pub(crate) fn try_get() -> Option<Arc<Self>> {
        EVENT_STATE.get().cloned()
    }

    /// Receives every event emitted after this call.
    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<AppEvent> {
        self.sender.subscribe()
    }

    pub fn send(&self, event: AppEvent) -> crate::Result<()> {
        // No subscriber is not an error: events are fire-and-forget.
        let _ = self.sender.send(event);
        Ok(())
    }

    // Values provided should not be used directly, as they are clones and are not guaranteed to be up-to-date
    pub async fn list_progress_bars() -> crate::Result<DashMap<Uuid, LoadingBar>>
    {
        let value = Self::get();
        Ok(value.loading_bars.clone())
    }

}

#[derive(Clone)]
#[serde_binhum::serde_binhum]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum AppEvent {
    Loading(LoadingPayload),
    Process(ProcessPayload),
    Instance(InstancePayload),
    InstanceGroupsChanged(InstanceGroupsChangedPayload),
    OnboardingChecklist(crate::state::OnboardingChecklist),
    InstallJob(std::sync::Arc<InstallJobSnapshot>),
    Command(CommandPayload),
    Warning(WarningPayload),
    Friend(FriendPayload),
    Notification(
        String,
    ),
    Log(LogPayload),
    /// Asks the UI to minimize its window, e.g. when a game starts.
    MinimizeWindow,
    /// Asks the UI to restore and focus its window, e.g. when a game exits.
    FocusWindow,
    GameOptionLocalesUpdated,
}



#[derive(Serialize, Debug, Clone)]
pub struct LoadingBar {
    // loading_bar_uuid not be used directly by external functions as it may not reflect the current state of the loading bar/hashmap
    pub loading_bar_uuid: Uuid,
    pub message: String,
    pub total: f64,
    pub current: f64,
    #[serde(skip)]
    pub last_sent: f64,
    pub bar_type: LoadingBarType,
    #[cfg(feature = "cli")]
    #[serde(skip)]
    pub cli_progress_bar: indicatif::ProgressBar,
}

#[derive(Serialize, Debug, Clone)]
pub struct LoadingBarId(Uuid);

// When Loading bar id is dropped, we should remove it from the hashmap
impl Drop for LoadingBarId {
    fn drop(&mut self) {
        let loader_uuid = self.0;
        tokio::spawn(async move {
            let event_state = EventState::get();
                        if let Some((_, bar)) =
                event_state.loading_bars.remove(&loader_uuid)
            {
                {
                    let loader_uuid = bar.loading_bar_uuid;
                    let event = bar.bar_type.clone();
                    let fraction = bar.current / bar.total;

                    let _ =
                        event_state.send(AppEvent::Loading(LoadingPayload {
                            fraction: None,
                            message: "Completed".to_string(),
                            event,
                            loader_uuid: loader_uuid.to_string(),
                        }));
                    tracing::trace!(
                        "Exited at {fraction} for loading bar: {:?}",
                        loader_uuid
                    );
                }

                // Emit event to indicatif progress bar arc
                #[cfg(feature = "cli")]
                {
                    let cli_progress_bar = bar.cli_progress_bar;
                    cli_progress_bar.finish();
                }
            }

        });
    }
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
#[serde_binhum::serde_binhum]
#[serde(tag = "type")]
#[serde(rename_all = "snake_case")]
pub enum LoadingBarType {
    LegacyDataMigration,
    DirectoryMove {
        old: String,
        new: String,
    },
    JavaDownload {
        version: u32,
    },
    PackFileDownload {
        instance_id: String,
        pack_name: String,
        icon: Option<String>,
        pack_version: String,
    },
    PackDownload {
        instance_id: String,
        pack_name: String,
        icon: Option<String>,
        pack_id: Option<String>,
        pack_version: Option<String>,
    },
    PackImport {
        pack_name: String,
    },
    MinecraftDownload {
        instance_id: String,
        instance_name: String,
    },
    ZipExtract {
        instance_id: String,
        instance_name: String,
    },
    PackExport {
        instance_id: String,
        instance_name: String,
    },
    ConfigChange {
        new_path: String,
    },
    CopyInstance {
        import_location: String,
        instance_name: String,
    },
    LauncherUpdate {
        version: String,
        current_version: String,
    },
}

#[derive(Serialize, Deserialize, Clone)]
pub struct LoadingPayload {
    pub event: LoadingBarType,
    pub loader_uuid: String,
    pub fraction: Option<f64>, // by convention, if optional, it means the loading is done
    pub message: String,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct WarningPayload {
    pub message: String,
}

#[derive(Clone)]
#[serde_binhum::serde_binhum]
#[serde(tag = "event")]
pub enum CommandPayload {
    InstallMod {
        id: String,
    },
    InstallVersion {
        id: String,
    },
    InstallModpack {
        id: String,
    },
    InstallServer {
        id: String,
    },
    LaunchInstance {
        id: String,
        server: Option<String>,
        singleplayer_world: Option<String>,
    },
    InstallSharedInstanceInvite {
        invite_id: String,
    },
    RunMRPack {
        // run or install .mrpack
        path: String,
    },
    PlayHostingServer {
        server_id: String,
        world_id: String,
    },
}

#[derive(Serialize, Deserialize, Clone)]
pub struct ProcessPayload {
    pub instance_id: String,
    pub uuid: String,
    pub event: ProcessPayloadType,
    pub message: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "snake_case")]
pub enum ProcessPayloadType {
    Launched,
    Finished,
}

#[derive(Clone)]
#[serde_binhum::serde_binhum]
pub struct InstancePayload {
    pub instance_id: String,
    #[serde(flatten)]
    pub event: InstancePayloadType,
}

#[derive(Clone)]
#[serde_binhum::serde_binhum]
pub struct InstanceGroupsChangedPayload {
    pub instance_ids: Vec<String>,
}

#[derive(Clone)]
#[serde_binhum::serde_binhum]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum InstancePayloadType {
    Created,
    Synced,
    ServersUpdated,
    ScreenshotsUpdated,
    WorldUpdated {
        world: String,
    },
    ServerJoined {
        host: String,
        port: u16,
        timestamp: String,
    },
    Edited,
    ContentInstallFinished {
        project_ids: Vec<String>,
    },
    ContentInstallFailed {
        project_ids: Vec<String>,
        message: String,
    },
    Removed,
}

#[derive(Clone)]
#[serde_binhum::serde_binhum]
#[serde(rename_all = "snake_case")]
#[serde(tag = "event")]
pub enum FriendPayload {
    FriendRequest { from: String },
    UserOffline { id: String },
    StatusUpdate { user_status: FriendStatusPayload },
    StatusSync,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct FriendStatusPayload {
    pub user_id: String,
    pub profile_name: Option<String>,
    pub last_update: String,
}

impl From<ariadne::users::UserStatus> for FriendStatusPayload {
    fn from(status: ariadne::users::UserStatus) -> Self {
        Self {
            user_id: status.user_id.to_string(),
            profile_name: status.profile_name,
            last_update: status.last_update.to_rfc3339(),
        }
    }
}

pub use self::log_types::*;

mod log_types {
    use crate::state::Log4jEvent;

    #[derive(Clone)]
    #[serde_binhum::serde_binhum]
    #[serde(tag = "type", rename_all = "snake_case")]
    pub enum LogEvent {
        Log4j(Log4jEvent),
        Legacy { message: String },
    }

    #[derive(Clone)]
    #[serde_binhum::serde_binhum]
    pub struct LogPayload {
        pub instance_id: String,
        #[serde(flatten)]
        pub event: LogEvent,
    }
}

#[derive(Debug, thiserror::Error)]
pub enum EventError {
    #[error("Non-existent loading bar of key: {0}")]
    NoLoadingBar(Uuid),

}
