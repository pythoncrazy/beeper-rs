pub mod accounts;
mod add_account;
mod anim;
mod behavior;
mod blocking;
mod bridge_texts;
mod call;
pub mod chat_list;
mod chat_theme;
mod chat_theme_window;
mod click;
mod command_palette;
pub mod commands;
pub mod composer;
mod confetti;
mod cursor;
mod dashed;
mod deeplink;
pub use deeplink::ACTIVATION_TOKEN_ARG;
mod delegate;
mod prelude;
use crate::prelude::*;
use style::cubic_bezier;
mod dialogs;
pub mod emoji;
mod enter_key;
mod focus;
mod format;
mod forward;
mod gallery;
mod gifs;
#[cfg(target_os = "linux")]
mod global_keys;
mod hairline;
pub mod hotkeys;
mod i18n;
mod idle;
mod images;
mod info;
mod integrations;
mod keys;
mod labels;
mod lift;
mod linkify;
mod links;
mod loads;
pub mod login;
mod lottie;
mod media_view;
mod members;
mod menu_keys;
mod menubar;
mod merge_editor;
mod merge_suggest;
mod merged;
mod message;
mod modals;
pub mod networks;
pub mod new_chat;
mod nickname;
mod notify;
mod nudge;
mod pdf;
mod phone;
mod pins;
mod popover;
mod portal;
mod profile;
pub mod rail;
mod reauth;
mod record;
pub mod reminders;
mod reply_line;
mod ring;
mod scheduled;
mod select;
mod selectable;
pub mod settings;
pub mod sortable;
mod sound;
mod spell;
mod time;
mod time_suggestions;
mod timeline;
pub mod toasts;
mod toggle;
#[cfg(target_os = "linux")]
mod tray;
#[cfg(not(target_os = "linux"))]
mod tray {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Event {
        Up,
        Activate,
        Show,
        Hide,
        Quit,
    }
    pub fn events(_: &[String; 2]) -> iced::futures::stream::Empty<Result<Event, String>> {
        unreachable!("only the Linux build shows a tray icon")
    }

    /// Electron's `app.badgeCount` on macOS, which Desktop's `setAppBadgeCount` sets: the count on the Dock icon, and
    /// none at 0. AppKit takes it on the main thread only, where the app updates.
    #[cfg(target_os = "macos")]
    pub fn dock_badge(count: u32) {
        let Some(mtm) = objc2::MainThreadMarker::new() else { return };
        let label = (count > 0).then(|| objc2_foundation::NSString::from_str(&count.to_string()));
        objc2_app_kit::NSApplication::sharedApplication(mtm).dockTile().setBadgeLabel(label.as_deref());
    }
}
pub mod style;
pub mod threads;
mod ui_theme;
mod units;
mod user_card;
mod vcard;
mod verify;
mod video;
mod view_once;
mod vlist;
mod voice;
mod wants;
pub mod windows;
pub mod zoom;

use crate::composer::{composer_with, load_draft, save_draft, Typo};
pub use crate::composer::{LinkState, Stash, Suggestion};
pub use crate::dialogs::{GroupDraft, GroupEdit, LabelDraft, LabelEdit, LabelPane, LabelSettings, LabelStep, PollDraft, PollEdit};
use crate::dialogs::{DEFAULT_LABEL_ICON, GROUP_SIZE, LABEL_SETTINGS_SIZE, LABEL_SHEET_SIZE};
use crate::i18n::{tr, trf, trn, trs, trx};
use crate::media_view::{decode_media, run_ffmpeg, Carousel, MediaWindow, TAB_SLIDE};
use crate::message::Rows;
pub use crate::message::TopOfThread;
use crate::settings::{hotkey_key, mcp_value, shown, AddToken, IntegrationsPage, StoragePage, EXPIRIES, HOTKEYS_RELAUNCH, STORAGE_DAYS};
pub use crate::settings::{search_settings, Expiry, HotkeyRec, SettingsHit, SettingsTab};
use crate::threads::{can_thread, Threads};
use blocking::block_action;
use chat_list::{filter_hit, FILTERS, F_ARCHIVED, F_LOW_PRIORITY, F_REQUESTS};
use forward::Forward;
use info::info_menu;
use integrations::TokenAsk;
use labels::{label_fill, label_glyph, label_rows};
use new_chat::{account_display_name, phone_digits, NewChat};
use pins::{bubble_text, pin_bubble, PinDrag};
use rail::{
    account_ids, in_rail_entry, network_space, rail_accounts, rail_label, rail_owner, rail_spaces, SpaceMenu, RAIL_MORE, RAIL_VIEWS,
};
use rail::{all_spaces, RailDrag, LABEL_NUDGE, RAIL_MENU};
use rail::{SpacesDraft, SpacesEdit, SPACES_DIVIDER, SPACES_SIZE};
use reminders::{remind_label, reminder_day};
use scheduled::next_send;
use time::{clock, day_label, day_of, locale_string, today, WEEKDAYS};
use toasts::{Toast, TOAST_TICK};
use units::human_size;
use user_card::UserHover;
use vcard::VCard;
use windows::{badge_sync, grown, read_window_state, write_window_state, MAIN_SIZE};

use crate::style::{brand_gray, ensure_fonts_loaded, initials, pick_menu_style, pick_style, AVATAR_GRADIENTS, SOLID_BARS};
use beeper_core::cloud::KlipyGif;
use beeper_core::config::{local_millis, parse_when_millis, rfc3339_from_millis};
use beeper_core::import::has_beeper_data;
use beeper_core::matrix::Outgoing;
use beeper_core::models::*;
use beeper_core::platform::{current_original_beeper_data_dir, open_url_or_path_command, DisplayServerKind, OsKind};
use beeper_core::prefs;
use beeper_core::search::{self, Search};
use beeper_core::store::NetworkSpace;
use beeper_core::with_defaults;
use iced::keyboard::{self, key::Named};
use iced::widget::{column, grid, operation, Grid};
use iced::{border, mouse, window};
use tokio::sync::{broadcast, Semaphore};

static AVATAR_SLOTS: Semaphore = Semaphore::const_new(8);

pub type El<'a> = Element<'a, UiMessage>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum InboxTab {
    #[default]
    AllChats,
    LowPriority,
    Archived,
    Reminders,
    SendLater,
    Requests,
    /// Desktop's Snoozed space, while snoozing is on.
    Snoozed,
}

impl InboxTab {
    pub fn label(self) -> &'static str {
        match self {
            Self::Archived => trx("Archive", "archive space name"),
            Self::Snoozed => trx("Snoozed", "space name for snoozed chats"),
            _ => tr(["Inbox", "Low Priority", "", "Reminders", "Send Later", "Requests"][self as usize]),
        }
    }

    const fn fallback(self) -> Option<[Self; 2]> {
        match self {
            Self::AllChats => Some([Self::Archived, Self::LowPriority]),
            Self::LowPriority => Some([Self::AllChats, Self::Archived]),
            Self::Archived => Some([Self::AllChats, Self::LowPriority]),
            _ => None,
        }
    }

    const fn filterable(self) -> bool {
        !matches!(self, Self::Reminders | Self::SendLater)
    }

    fn empty(self) -> (&'static str, &'static str) {
        let (head, hint) = [
            ("You've hit inbox zero!", ""),
            ("No messages in Low Priority", ""),
            ("Your Archive is empty", ""),
            ("You don't have any Reminders set", "Set one up by right-clicking a chat in the inbox and selecting Remind Me"),
            ("You don't have any Send Later messages", "Send a message later by clicking the clock icon in the composer"),
            ("You have no messages", ""),
            ("You don't have any snoozed chats", ""),
        ][self as usize];
        (tr(head), tr(hint))
    }
}

/// The hotkeys of the filters before Archived.
const CYCLE: &str = "Cycle Chats (hold shift to reverse)";
const FILTER_HOTKEYS: [&str; 5] = ["Filter: Unread", "Filter: Drafts", "Filter: Unanswered", "Filter: DMs", "Filter: Groups"];
/// The hotkeys that act on the sign-in window and before sign-in. Desktop binds all hotkeys there, but the others act
/// on chats and on the command bar, which Desktop does not draw before the onboarding ends.
const SIGN_IN_HOTKEYS: [&str; 11] = [
    "Keyboard Shortcuts",
    "Minimize To Tray",
    "Quit App",
    "Reload App",
    "Report a Problem",
    "Reset Zoom",
    "Settings",
    "Toggle Sidebar",
    "Toggle Space Bar",
    "Zoom In",
    "Zoom Out",
];

/// Desktop's membership events, which the timeline groups.
fn membership(m: &Message) -> bool {
    m.message_type.as_deref() == Some("MEMBERSHIP")
}

/// Desktop's `getComposerUnavailableNotice`: the reason that the chat has no composer, under the last message. An
/// upgraded chat whose new room is in the list shows a link in place of the composer, and a blocked person that you
/// can unblock shows an Unblock link.
fn unavailable(st: &BeeperStore, chat: &Chat) -> Option<String> {
    match &chat.replacement_room {
        Some(room) => st.resolve_chat_idx(room).is_none().then(|| tr("Chat was upgraded.").into()),
        None if st.user_blocked(chat) => (chat.block & NO_UNBLOCK != 0).then(|| {
            let network = network_name(&chat.account_id);
            trf("You blocked %1$s. Unblock them in %2$s.", &[&chat.title, &network])
        }),
        None => chat.is_read_only.then(|| tr("Messaging isn't available in this chat").into()),
    }
}

/// An item of the composer context menu.
#[derive(Debug, Clone)]
pub enum MenuEdit {
    Replace(String),
    Learn,
    Cut,
    Copy,
    Paste,
}

#[derive(Clone)]
pub enum UiMessage {
    Noop,
    /// A virtual list must build other rows, or its scroll stopped.
    Relist,
    /// A view shows avatars or media that no task loads yet.
    LoadWanted,
    /// Desktop's toasts: the status banner and the older toasts above it, their timeout, and their buttons.
    Toast(toasts::Msg),
    /// Desktop's chat list (ThreadList): its tabs and filters, the chat menu and flags, archive and read, multi-select, and the chat actions.
    ChatList(chat_list::Msg),
    /// Desktop's space bar (rail): its spaces, their order and drags, the floating rail, and the width of the sidebar.
    Rail(rail::Msg),
    SelectChat(String),
    /// Desktop's composer.
    Composer(composer::Msg),
    /// The timeline of a chat.
    Message(message::Msg),
    Emoji(emoji::EmojiMsg),
    Upserted(Box<Message>),
    ChatUpserted(Box<Chat>),
    Typing(String),
    /// Desktop notifications.
    Notify(notify::Msg),
    /// The windows: their open, close, focus, resize and maximize, the tray, the relaunch, and a second launch of the app.
    Window(windows::Msg),
    /// Desktop's `toggleIncognitoMode` from a hotkey or the command bar, with its toast.
    ToggleIncognito,
    /// Desktop's "Confetti" command (`fireConfetti`).
    Confetti,
    /// Desktop's `toggleRedactedMode`: "Redact names and pictures" and "Unredact names and pictures".
    ToggleRedacted,
    /// Desktop's Help menu "Check for Updates": the updater checks the fork's testing releases.
    CheckUpdates,
    /// The result of the check the user asked for: the toast names the newer release with its install and skip
    /// buttons, says the app is up to date, or names the error.
    UpdateChecked(Result<beeper_core::update::UpdateOutcome, beeper_core::update::UpdateError>),
    /// The result of the silent check at boot: it shows only a newer release the user has not skipped, and never
    /// an error.
    BootUpdateChecked(Result<beeper_core::update::UpdateOutcome, beeper_core::update::UpdateError>),
    /// Install the newer release the last check found over the running binary, and relaunch into it.
    InstallUpdate,
    /// The result of an install: the app relaunches into the new binary, or the toast names the error.
    UpdateInstalled(Result<beeper_core::update::UpdateOutcome, beeper_core::update::UpdateError>),
    /// Do not offer the release the last check found again.
    SkipUpdate,
    /// Desktop's GIF and sticker picker: the GIF search, the sticker packs, and the picked media for the composer.
    Gifs(gifs::Msg),
    /// Desktop's chat reminders: Remind me, If no reply, the due reminders and the Reminders list.
    Reminders(reminders::Msg),
    /// Desktop's `TimeSuggestionsPreference` in General settings.
    TimeSuggestions(time_suggestions::Msg),
    /// Desktop's command bar.
    CommandBar(commands::Msg),
    /// Desktop's Send Later: the time of the composer, and the scheduled messages with their menu.
    Scheduled(scheduled::Msg),
    /// Ends the typing notices 3 seconds after the last key.
    TypingTick,
    /// Desktop's throttled draft save, 5 seconds after a composer change.
    SaveDrafts,
    /// Desktop's `SwitchChatHoverCard` of the composer: shows the chats of the person on your other accounts.
    SwitchCard,
    /// Desktop's `composeSwitchTargets.onSelect`: the chat of the person on another account.
    SwitchChat(String),
    /// Desktop's threaded replies.
    Thread(threads::Msg),
    /// A message of the thread pane, which the thread pane handles.
    InThread(Box<UiMessage>),
    /// Desktop's chat themes: the wallpaper and bubble color of a chat or of the default theme.
    ChatTheme(chat_theme::Msg),
    /// Desktop's `PollCreatorBrowserWindow` for a chat.
    OpenPollCreator(String),
    Poll(window::Id, PollEdit),
    /// Desktop's `CreateLabelBrowserWindow`.
    /// Desktop's `EditSidebarBrowserWindow`.
    OpenEditSpaces,
    Spaces(SpacesEdit),
    /// Desktop's `editGroup`: the Edit Group window of a chat.
    OpenEditGroup(String),
    /// Desktop's `editGroup(thread, "personal")`: the Edit Chat for Me window.
    OpenEditForMe(String),
    /// Desktop's Chat Info panel: the description, the note, the media and bookmarks lists, the personal name and disappearing messages.
    Info(info::Msg),
    /// Desktop's `native` `BrandSelect`: the context menu of its options.
    Select(select::Msg),
    Group(GroupEdit),
    Profile(profile::Msg),
    /// Desktop's labels: their windows, the Edit Labels switches, mute, Show in Inbox, and the undo of a change or a deletion.
    Labels(labels::Msg),
    /// Desktop's `Txe`: undoes the last action, with an "Undo:" toast.
    UndoAction,
    /// Desktop's BrandUserHoverCard: the card of a user that shows after the pointer rests on their name or avatar.
    UserCard(user_card::Msg),
    /// Desktop's forward dialog: the chats to forward the selected messages to.
    Forward(forward::Msg),
    /// Desktop's Media window and full-screen carousel: the tabs, filters, selection and menus of the media of a chat.
    Media(media_view::Msg),
    Modifiers(keyboard::Modifiers),
    WindowKey(window::Id, Key, keyboard::Modifiers),
    /// Escape in a text input, which unfocuses it.
    InputEscape(window::Id),
    RunHotkey(&'static str),
    /// Runs the messages in order.
    Commands(Vec<UiMessage>),
    /// Desktop's New Chat: its drafts, the contact and user search, the networks of a contact, and the start of a chat or group.
    NewChat(new_chat::Msg),
    /// The members of a chat in Chat Info: Add members, admins, removal, and the direct chat with a member.
    Members(members::Msg),
    /// Desktop's block and unblock of a direct chat, with Report spam, and the Blocked users window.
    Blocking(blocking::Msg),
    Nudge(nudge::Msg),
    /// Desktop's merged chats: Unmerge.
    Merged(merged::Msg),
    /// Desktop's merge suggestions and the nudge of the composer switcher of a merged chat.
    MergeSuggest(merge_suggest::Msg),
    /// Desktop's account nicknames and the Account Nickname window.
    Nickname(nickname::Msg),
    /// The keyboard focus of the controls of a window: Tab, and the mouse press that ends it.
    Focus(focus::Msg),
    Capabilities(String, Result<serde_json::Value, String>),
    /// Desktop's Settings window.
    Settings(settings::Msg),
    /// The chat accounts: Settings > Accounts, an account's settings and Show in Inbox, its removal, and its error banner.
    Accounts(accounts::Msg),
    /// The networks of the Add an Account window and of the onboarding, and their accounts menu.
    Networks(networks::Msg),
    ToggleRightPanel,
    /// Settings > Hotkeys: the hotkey switches, the shortcut recorder, and the Keyboard Shortcuts list.
    Hotkeys(hotkeys::Msg),
    /// Desktop's zoom.
    Zoom(zoom::Msg),
    /// The avatars, media, quotes and media resolves that tasks load for the views.
    Loaded(loads::Msg),
    Voice(voice::Msg),
    Record(record::Msg),
    /// The 1:1 call: placing or accepting it and starting its audio, and ending it.
    Call(call::Msg),
    Video(video::Msg),
    /// Desktop's view-once media: its viewer, its views and the Play queue of a chat.
    ViewOnce(view_once::Msg),
    Gallery(gallery::Msg),
    /// Opens the emoji picker for a quick reaction (see [`emoji::Picker::pref`]), or closes it.
    QuickEmoji(Option<u8>),
    AnimationTick,
    Pushed(Result<(), String>),
    /// The scroll of the timeline: the jump to its bottom, and the load of older messages at its top.
    Timeline(timeline::Msg),
    /// Desktop's idle state, which stops the open chat from reading what comes in.
    Idle(idle::Msg),
    Ask(Option<Confirm>),
    /// The close of Desktop's recovery key reminder (`dismissRecoveryCodeReminder`).
    DismissRecoveryReminder,
    /// Close Desktop's "Your incognito trial is over" over the composer.
    DismissTrialOver,
    Logout,
    LoggedOut(Result<(), String>),
    /// Settings > Integrations: the Desktop API tokens and connections, Remote Access, and the MCP install.
    Integrations(integrations::Msg),
    OpenQuickLook(String, String),
    /// Opens a window of [`modals::Modal`] over the window where the action was, Desktop's `setVisibleModal`.
    OpenModal(modals::Modal, Option<window::Id>),
    OpenUrl(String),
    /// The result of opening a URL in the browser.
    Opened(Result<(), String>),
    /// Electron's `showItemInFolder` of a saved file.
    ShowInFolder(std::path::PathBuf),
    CloseModals,
    /// The pointer came onto (true) or left the header card of the chat, or its member list.
    HeaderHover(bool),
    /// The 500 ms after the pointer left the header card of this generation ran out.
    HeaderHoverEnd(u32),
    /// Desktop's menu bar.
    MenuBar(menubar::Msg),
    /// Desktop's pinned chats grid: the hover of a tile, and the drag that orders the pins.
    Pins(pins::Msg),
    /// Desktop's keyboard reordering of its `dnd-kit` sortables.
    Sort(sortable::Msg),
    /// A message from a chat window, handled with its pane.
    InWindow(window::Id, Box<UiMessage>),
    KeyPressed(Key, Modifiers),
    /// Text that a key typed outside of a text field in a window.
    WindowText(window::Id, String),
    StoreChanged,
    /// A room that a `beeper://join-matrix-room` link joined.
    RoomJoined(Result<String, String>),
    /// The network became available or unavailable.
    Online(bool),
    /// The computer woke from sleep.
    Resumed,
    PillHover(bool),
    Login(LoginMsg),
    Verify(verify::VerifyMsg),
    Reauth(reauth::ReauthMsg),
    EnterKey(enter_key::KeyMsg),
    /// Desktop's `openNewAccountInNewWindow` for a network, or `reauthenticate` for a login of it.
    OpenAddAccount(String, Option<String>),
    AddAccount(window::Id, add_account::AddMsg),
}

struct StoreFeed(SharedStore, u8);

impl std::hash::Hash for StoreFeed {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.1.hash(state);
    }
}

fn feed<T: Clone + Send + 'static>(rx: broadcast::Receiver<T>, f: fn(T) -> UiMessage) -> impl iced::futures::Stream<Item = UiMessage> {
    iced::futures::stream::unfold(rx, move |mut rx| async move {
        match rx.recv().await {
            Ok(v) => Some((f(v), rx)),
            Err(broadcast::error::RecvError::Lagged(_)) => Some((UiMessage::StoreChanged, rx)),
            Err(broadcast::error::RecvError::Closed) => None,
        }
    })
}

impl std::fmt::Debug for UiMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("UiMessage")
    }
}

/// Starts Rusty-Beeper again with the same arguments and ends this one: after a sign-out, the store opens on clean data.
fn restart() -> ! {
    let exe = std::env::current_exe().expect("path of the running Rusty-Beeper");
    std::process::Command::new(exe).args(std::env::args_os().skip(1)).spawn().expect("restart Rusty-Beeper");
    std::process::exit(0);
}

fn network_name(account_id: &str) -> &'static str {
    account_network(account_id).display_name
}

/// Desktop's mute reason of the chat menu: all labels of the chat are muted, or for a chat without labels,
/// notifications of its account are off.
fn muted_by(st: &BeeperStore, c: &Chat) -> Option<String> {
    if st.feature("labels-v2").on && !c.label_ids.is_empty() {
        let labels: Option<Vec<&Label>> = c.label_ids.iter().map(|id| st.labels.iter().find(|l| &l.id == id && l.muted)).collect();
        return Some(match labels?[..] {
            [l] if !l.name.trim().is_empty() => trf("Muted by Label %s", &[&l.name.trim()]),
            [_] => tr("Muted by Label").into(),
            ref all => trn("Muted by %d Label", "Muted by %d Labels", all.len(), &[&all.len()]),
        });
    }
    let off = !st.settings.account(&c.account_id).notifications;
    off.then(|| trf("Muted by %s", &[&behavior::account_name(st, &c.account_id)]))
}

/// Desktop's `userDisplayText`: the nickname of a chat account (`customName`), or its user.
fn account_user(st: &BeeperStore, account_id: &str) -> String {
    st.custom_name(account_id).map_or_else(|| default_account_user(st, account_id), str::to_string)
}

/// Desktop's `defaultUserDisplayText`: the user of a chat account, as the account's network shows them.
fn default_account_user(st: &BeeperStore, account_id: &str) -> String {
    let b = st.bridge_accounts.iter().find(|b| b.account_id == account_id);
    let r = b.and_then(|b| b.remote_profile.clone()).unwrap_or_default();
    [r.name, r.username, r.phone, r.email].into_iter().flatten().find(|s| !s.is_empty()).unwrap_or_default()
}

/// Desktop's `hasMultipleAccountsOnSameBridgeType`: you have another account of the bridge of `account_id`.
fn several_accounts(st: &BeeperStore, account_id: &str) -> bool {
    let kind = st.bridge_accounts.iter().find(|b| b.account_id == account_id).map(|b| &b.bridge_type);
    kind.is_some_and(|k| st.bridge_accounts.iter().filter(|b| &b.bridge_type == k).count() > 1)
}

/// Desktop's platforms with `CANNOT_MESSAGE_SELF` or `NO_SUPPORT_SINGLE_THREAD_CREATION`, by network.
const NO_SELF_CHATS: [&str; 14] = [
    "twitter",
    "telegram",
    "slack",
    "discord",
    "facebook",
    "linkedin",
    "imessage",
    "gmessages",
    "googlechat",
    "grokbot",
    "muse",
    "gvoice",
    "chatgpt-dots",
    "tumblr",
];

/// Desktop's `findSingleThreadWithUserID(user.id)` for the user of an account: the note chat of the Beeper account,
/// or a direct chat of the account with nobody but you and its bots.
fn self_chat<'s>(st: &'s BeeperStore, account: &str) -> Option<&'s Chat> {
    if account == "hungryserv" {
        return st.find_chat(NOTE_CHAT_ID);
    }
    let profile = st.bridge_accounts.iter().find(|b| b.account_id == account)?.remote_profile.clone().unwrap_or_default();
    let phone = profile.phone.as_deref().map(new_chat::phone_digits);
    let me = |u: &User| {
        u.is_self == Some(true)
            || u.is_network_bot == Some(true)
            || phone.is_some() && u.phone_number.as_deref().map(new_chat::phone_digits) == phone
            || profile.username.is_some() && u.username == profile.username
    };
    st.chats.iter().find(|c| c.account_id == account && c.chat_type == "single" && c.participants.items.iter().all(me))
}

/// Desktop's `canMessageSelf`: the account is connected, and its network makes a chat with yourself or it has one.
fn can_message_self(st: &BeeperStore, account: &str) -> bool {
    let connected = account == "hungryserv" || st.bridge_accounts.iter().any(|b| b.account_id == account && b.state == "CONNECTED");
    connected && (!NO_SELF_CHATS.contains(&brand_key(account)) || self_chat(st, account).is_some())
}

/// Desktop's `FMt` of Settings > Devices: the accounts with a phone number that can message you, and the number.
fn link_phones(st: &BeeperStore) -> Vec<(String, String)> {
    let phones = st.bridge_accounts.iter().filter_map(|b| Some((b, b.remote_profile.as_ref()?.phone.clone()?)));
    phones.filter(|(b, _)| can_message_self(st, &b.account_id)).map(|(b, p)| (b.account_id.clone(), fmt_phone(&p))).collect()
}

/// Desktop's `aRt`, the text of "Send a link to %s".
const INSTALL_LINK: &str = "Install Beeper on your phone: https://www.beeper.com/download";

/// Desktop's `composeSwitchTargets` of the account variant: in a single chat on an account with other accounts of its
/// bridge, the chat and the chats with the same person on those accounts (`getAltAccountThreads`).
fn switch_targets(st: &BeeperStore, chat: &Chat) -> Option<Vec<String>> {
    fn other(c: &Chat) -> Option<&User> {
        c.participants.items.iter().find(|u| u.is_self != Some(true))
    }
    let them = other(chat).filter(|_| chat.chat_type == "single" && several_accounts(st, &chat.account_id))?;
    let kind = st.bridge_accounts.iter().find(|b| b.account_id == chat.account_id).map(|b| &b.bridge_type);
    let alts: Vec<&str> = st
        .bridge_accounts
        .iter()
        .filter(|b| b.account_id != chat.account_id && Some(&b.bridge_type) == kind)
        .map(|b| b.account_id.as_str())
        .collect();
    // Desktop's `findMostRecentSingleThread` of each account, by the username, the phone, the email, then the ID.
    let keys: [fn(&User) -> Option<&str>; 4] =
        [|u| u.username.as_deref(), |u| u.phone_number.as_deref(), |u| u.email.as_deref(), |u| Some(u.id.as_str())];
    // The direct chats of the other accounts, from one pass over the chats, since the composer looks each frame.
    let singles: Vec<(&Chat, &User)> = (st.chats.iter())
        .filter(|c| c.chat_type == "single" && alts.contains(&c.account_id.as_str()))
        .filter_map(|c| Some((c, other(c)?)))
        .collect();
    let newest = |account: &str, same: &dyn Fn(&User) -> bool| {
        let single = singles.iter().filter(|(c, u)| c.account_id == account && same(u)).map(|(c, _)| *c);
        single.max_by(|a, b| a.last_activity.cmp(&b.last_activity))
    };
    let mut found: Vec<&Chat> = keys
        .iter()
        .filter_map(|k| Some((k, k(them).filter(|v| !v.is_empty())?)))
        .map(|(k, v)| alts.iter().filter_map(|a| newest(a, &|u: &User| k(u) == Some(v))).collect())
        .find(|f: &Vec<&Chat>| !f.is_empty())
        .unwrap_or_default();
    found.sort_by(|a, b| b.last_activity.cmp(&a.last_activity));
    Some(std::iter::once(chat).chain(found).map(|c| c.id.clone()).collect())
}

/// Desktop's `Up`: the network of an account, or its nickname, and its user when another listed account has the same
/// network.
fn account_option(st: &BeeperStore, account_id: &str, listed: &[String]) -> String {
    let n = network_label(account_id);
    if listed.iter().filter(|a| network_label(a) == n).count() < 2 {
        return st.custom_name(account_id).unwrap_or(n).into();
    }
    format!("{n} — {} (cloud)", account_display_name(st, account_id, listed))
}

/// Desktop's `userProfileLink`: the web profile of the other person of a chat, on the networks that have one.
fn profile_link(c: &Chat) -> Option<String> {
    let u = c.participants.items.iter().find(|u| u.is_self != Some(true)).filter(|_| c.chat_type == "single")?;
    user_profile_link(&c.account_id, u)
}

/// Desktop's `getUserProfileLink` of user `u` of account `account_id`.
fn user_profile_link(account_id: &str, u: &User) -> Option<String> {
    use beeper_core::models::NetworkKind::*;
    let name = u.username.as_deref().unwrap_or_default();
    Some(match account_network(account_id).kind {
        TwitterX => format!("https://x.com/{name}"),
        Telegram => format!("https://t.me/{name}"),
        Instagram => format!("https://www.instagram.com/{name}/"),
        LinkedIn => format!("https://www.linkedin.com/in/{name}/"),
        Tumblr => format!("https://www.tumblr.com/{name}"),
        IMessage => format!("imessage://{}", u.email.as_deref().or(u.phone_number.as_deref()).unwrap_or_default()),
        _ => return None,
    })
}

fn brand_key(account_id: &str) -> &'static str {
    account_network(account_id).bridge_id
}

/// Desktop's `sanitize-filename`: the name without path characters, control characters and trailing dots or spaces.
fn safe_file_name(name: &str) -> String {
    let name: String = name.chars().filter(|c| !r#"/\?<>:*|""#.contains(*c) && !c.is_control()).collect();
    name.trim_end_matches(['.', ' ']).into()
}

/// Desktop's Copy text of a message: its attachment label, its text and the links the text lacks.
/// Desktop's `Wh`: with `stamp`, the time and the sender come first. With `many` messages, each one has the sender
/// and the reactions.
fn copy_text(m: &Message, stamp: bool, many: bool) -> String {
    let text = m.text.as_deref().unwrap_or_default();
    let links = m.links.iter().map(|l| l.url.as_str()).filter(|u| !text.contains(u));
    let mut counts: Vec<(&str, usize)> = vec![];
    for r in m.reactions.iter().filter(|_| many) {
        match counts.iter_mut().find(|c| c.0 == r.reaction_key) {
            Some(c) => c.1 += 1,
            None => counts.push((&r.reaction_key, 1)),
        }
    }
    let reactions =
        (!counts.is_empty()).then(|| format!("({})", counts.iter().map(|(k, n)| format!("{k} {n}")).collect::<Vec<_>>().join(" · ")));
    let body = std::iter::once(text).chain(links).map(str::to_string).chain(reactions);
    let body = body.filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n");
    let name = format!("{}:", m.sender_name.as_deref().unwrap_or("(Unknown)"));
    let head = stamp.then(|| format!("[{}]", locale_string(&m.timestamp))).into_iter();
    head.chain((stamp || many).then_some(name))
        .chain(notify::attachment_text(&m.attachments, false))
        .chain((!body.is_empty()).then_some(body))
        .collect::<Vec<_>>()
        .join(" ")
}

/// `dir/name`, or `dir/stem (n).ext` with the first free `n`.
/// Desktop's `downloadsDirPath`: the chosen folder, or the downloads folder of the OS.
/// Desktop's `humanized` of a hotkey: the label of the first combination of its `keys`, empty when it is disabled.
pub(crate) fn hotkey_text(keys: &str) -> String {
    // The tooltips and menus in view show their hotkeys each time they draw.
    thread_local!(static MEMO: style::Memo<String, String> = Default::default());
    style::memo(&MEMO, keys.to_owned(), || prefs::hotkey_label(keys.split(", ").next().unwrap_or_default()))
}

/// The key caps of [`hotkey_text`].
pub(crate) fn hotkey_caps(keys: &str) -> Vec<String> {
    hotkey_text(keys).split_whitespace().map(String::from).collect()
}

/// The hotkeys whose keys are the accelerators of the tray menu (Desktop's `MINIMIZE_TO_TRAY` and `QUIT_APP`).
pub(crate) const TRAY_HOTKEYS: [&str; 2] = ["Minimize To Tray", "Quit App"];

/// The keys of [`TRAY_HOTKEYS`].
fn tray_hotkeys(s: &BeeperSettings) -> [String; 2] {
    TRAY_HOTKEYS.map(|h| s.hotkey_keys(h).to_string())
}

fn downloads_dir(s: &BeeperSettings) -> std::path::PathBuf {
    match s.downloads_dir.as_str() {
        "" => beeper_core::platform::resolve_home_dir(&std::env::vars().collect()).join("Downloads"),
        dir => dir.into(),
    }
}

fn unused_path(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    let names = std::iter::once(name.to_string()).chain((1..).map(|i| format!("{stem} ({i}){ext}")));
    names.map(|n| dir.join(n)).find(|p| !p.exists()).expect("a free file name")
}

fn ghost(p: &Palette, r: f32) -> impl Fn(&Theme, button::Status) -> button::Style + Copy {
    btn_style([CLEAR, p.hover, p.selected], [p.text; 3], r)
}

/// The time from one frame of the animation clock to the next: 50 frames a second.
const FRAME: Duration = Duration::from_millis(20);

/// Desktop's `--animation-timing`, in seconds.
const HOVER_FADE: f32 = 0.1;

/// The hotkey of a [`menu_item`] that opens a submenu, which shows Desktop's `ChevronRight` instead.
const SUBMENU: &str = "›";

/// Desktop's `.menu-item .check-column`: FontAwesome's check at 10 px in the middle of 14, then the row's 9 px gap.
fn menu_check<'a>(on: bool) -> El<'a> {
    container(container(on.then(|| ic(icon::TICK, 10.0))).center_x(14)).padding(Padding::ZERO.right(9.0)).into()
}

/// A row of a dropdown or context menu. Without a message it is greyed out.
fn menu_item<'a>(
    p: &Palette, lead: Option<El<'a>>, label: String, hotkey: impl iced::widget::text::IntoFragment<'a>, msg: Option<UiMessage>,
) -> El<'a> {
    let hotkey = hotkey.into_fragment();
    // Desktop's chevron is 1em, in the color of the row's text.
    let aside = match hotkey == SUBMENU {
        true => ic(icon::CHEVRON, rem(13.0)).into(),
        // `.menu-item .hotkey` has tabular figures.
        false => {
            menu_keys::hotkey(t(hotkey, 13.0, tabular(Weight::Normal)).line_height(Pixels(rem(MENU_LINE))), Color { a: 0.5, ..p.strong })
        }
    };
    let line = row![].push(lead).push(txt(label, 13.0).line_height(Pixels(rem(MENU_LINE)))).push(Space::new().width(Fill)).push(aside);
    menu_line(p, line, msg)
}

/// A menu row with the content `line`. Without a message it is greyed out.
fn menu_line<'a>(p: &Palette, line: Row<'a, UiMessage>, msg: Option<UiMessage>) -> El<'a> {
    let style = btn_style([CLEAR, p.menu_hover, p.menu_hover], [p.text, Color::WHITE, Color::WHITE], 4.0);
    let line = line.align_y(Center);
    let line = button(line).padding([3, 8]).width(Fill).style(style).on_press_maybe(msg.clone());
    container(menu_keys::row(line, msg)).padding([1, 5]).into()
}

/// Desktop's `menu-item section-header`: a grey heading row of a menu, as high as a menu row, in 11 px text.
fn menu_heading<'a>(p: &Palette, label: String) -> El<'a> {
    let label = crate::style::fixed(label, 11.0, Weight::Medium).color(p.weak).wrapping(iced::widget::text::Wrapping::None);
    container(label).padding([0, 13]).center_y(menu_pitch()).width(Fill).clip(true).into()
}

pub(crate) const ISSUES_URL: &str = "https://github.com/pythoncrazy/beeper-rs/issues";
pub(crate) const CHANGELOG_URL: &str = "https://www.beeper.com/changelog/desktop";
const FEEDBACK: &str = "Tell us what to improve in Rusty-Beeper.";
const ORANGE: Color = Color::from_rgb8(245, 76, 3);
/// The confirmation dialog that shows, with what it acts on.
#[derive(Clone, Debug, PartialEq)]
pub enum Confirm {
    /// The logout of this device, or of another device (by id) of the account in Settings > Devices.
    Logout(Option<String>),
    DismissReminders,
    /// Desktop's `confirmDeleteThread` of the selected chats, or of the chat of the menu.
    DeleteChats(Vec<String>),
    DeleteMessages(Vec<String>),
    /// Archive all read chats (true), or all chats.
    ArchiveAll(bool),
    ArchiveWeek,
    MarkAllRead,
    /// The clear of the selected storage (0), of the cache (1) or of the storage of a chat (2).
    Clear(u8),
    RevokeConnection(String),
    RemoteAccess,
    DeleteLabel(String),
    LeaveChat(String),
    /// Make Group Admin and Remove from Group, as (chat, user).
    MakeAdmin(String, String),
    RemoveMember(String, String),
    RemoveAccount(String),
    /// Desktop's `confirmBlockUser` (true) and `confirmUnblockUser` of a DM, then their "%s Is Disconnected" dialogs.
    Block(String, bool),
    BlockOffline(String, bool),
    /// Desktop's "Privacy notice" before the first transcription of a voice note.
    Transcribe,
    /// Desktop's "Room encryption" step of New Chat before it creates a Matrix group of more than one person.
    RoomEncryption,
    /// Desktop's `confirmUnmergeUnion` of a merged chat.
    Unmerge(String),
    /// Desktop's "Disconnect Discord Server?" before the switch of a connected Discord server turns off, as (account,
    /// server).
    DisconnectServer(String, String),
    /// Desktop's "Remove %s?" of an installed sticker pack that a bridge imported.
    RemovePack(String),
}

impl Confirm {
    /// Whether the dialog shows in the Settings window.
    pub(crate) fn in_settings(&self) -> bool {
        use Confirm::*;
        matches!(self, Logout(_) | Clear(_) | RevokeConnection(_) | RemoteAccess | RemoveAccount(_) | DisconnectServer(..) | RemovePack(_))
    }
}
/// Desktop opens its `prefs` window at 800 x 740, in the middle of the screen.
const SETTINGS_SIZE: Size = Size::new(800.0, 740.0);
/// Desktop's default "Quick reaction emoji".
/// Wide enough for "Copy Entire Message with Timestamp" on one line.
const MESSAGE_MENU_W: f32 = 270.0;
/// Desktop's `minSidebarWidth`, the least width of the thread pane and of the chat beside it.
const MIN_PANE_W: f32 = 240.0;
/// Desktop's `.menu-item` line: 13 px text at the 1.4 line height of `html`.
const MENU_LINE: f32 = 13.0 * 1.4;
/// Where Chromium's `MenuController::CalculateMenuBounds` puts a native context menu of the size `menu` that opens at
/// the cursor `at`, with the window as the screen: below the cursor when it fits, else above it when that fits, and moved
/// back inside the edges. Electron's menus on Linux are Chromium's, which do not flip to the left of the cursor.
fn menu_spot(at: Point, menu: Size, area: Size) -> Point {
    let h = menu.height;
    let y = match at.y + h <= area.height {
        true => at.y,
        false if at.y - h >= 0.0 => at.y - h,
        false => at.y,
    };
    Point::new(at.x.clamp(0.0, (area.width - menu.width).max(0.0)), y.clamp(0.0, (area.height - h).max(0.0)))
}

/// The pitch of Desktop's `.menu-item`: the line in rem, 3 px of padding on each side, and a collapsed 2 px margin.
fn menu_pitch() -> f32 {
    rem(MENU_LINE) + 8.0
}
/// Desktop's `qL` inbox visibility options of an account, with their labels.
const INBOX_OPTIONS: [(&str, &str); 3] = [("all", "All Messages"), ("dmOnly", "Only DMs"), ("none", "None")];
const ACCOUNT_SUB_W: f32 = 160.0;

fn inbox_label(label: &'static str) -> &'static str {
    match label {
        "All Messages" => tr(label),
        _ => trx(label, "inbox visibility option"),
    }
}
/// Desktop's `--chat-view-bubble-padding-x`, which also insets the message footer.
const BUBBLE_PAD_X: f32 = 11.0;
/// Desktop's `--chat-view-bubble-padding-y`.
const BUBBLE_PAD_Y: f32 = 8.0;
/// The widths of the Copy, Remind Me, Label and Snooze submenus of the chat menu.
const SUB_MENU_W: [f32; 4] = [124.0, 257.0, 180.0, 257.0];

/// A flag as the chat menus show it: "Mark as Read" is for every unread chat.
fn has_flag(c: &Chat, flag: ChatFlag) -> bool {
    match flag {
        ChatFlag::MarkedUnread => c.is_unread(),
        f => c.flag(f),
    }
}

fn checkbox<'a>(p: &Palette, on: bool) -> El<'a> {
    let (bg, ring) = if on { (p.main, CLEAR) } else { (CLEAR, p.toggle_off) };
    let check = on.then(|| ic(icon::CHECK, 12.0).color(Color::WHITE));
    container(check).center(16).style(bordered_box(bg, ring, 1.5, 8.0)).into()
}

/// CSS `flex-wrap` with `justify-content: space-between`: rows of `items` of `size` in `width`, 10px apart at least.
fn spread(items: Vec<El<'_>>, size: f32, width: f32) -> El<'_> {
    let per = ((width + 10.0) / (size + 10.0)) as usize;
    let mut items = items.into_iter().peekable();
    let mut rows = Column::new().spacing(12);
    while items.peek().is_some() {
        let line: Vec<El> = items.by_ref().take(per).collect();
        let n = line.len() as f32;
        rows = rows.push(Row::with_children(line).spacing((width - n * size) / (n - 1.0).max(1.0)));
    }
    rows.into()
}

/// Desktop's `CheckboxPlus`: a plus until it is checked.
fn checkbox_plus<'a>(p: &Palette, on: bool) -> El<'a> {
    match on {
        true => checkbox(p, true),
        false => container(platform(ic(icon::ADD, 10.0).color(p.sub))).center(16).style(bordered_box(CLEAR, p.sub, 1.5, 8.0)).into(),
    }
}

/// The backdrop of a modal, a sheet or a menu, which fills its window: Desktop's `.portal` of a popover, its
/// `.modal-container` and `.modal-dimmer`, and the `SheetFrame-module__scrim` of a sheet. The backdrop takes the
/// pointer wherever the layer on it does not, so that what is under it shows no hover, takes no press or wheel and
/// sets no cursor: an iced `Stack` levitates the cursor of its lower layers over a layer that has an interaction.
fn backdrop<'a, M: 'a>(layer: impl Into<Element<'a, M>>) -> iced::widget::MouseArea<'a, M> {
    mouse_area(layer).interaction(mouse::Interaction::Idle)
}

/// The space above and below the rows of a [`menu_card`].
const MENU_PAD: f32 = 4.0;

/// Desktop's context menu: `items` with [`MENU_PAD`] above and below them, in a [`menu_frame`] `w` wide.
fn menu_card<'a>(p: &Palette, items: Column<'a, UiMessage>, w: impl Into<Length>) -> iced::widget::Container<'a, UiMessage> {
    menu_frame(p, items.padding([MENU_PAD, 0.0]), w)
}

/// Desktop's `.menu-list`: `content` in a card `w` wide with a 6 px radius and a 1 px border, under the two shadows of
/// `--shadows-menu`, `0 2px 8px #00000017` and `0 8px 24px 6px #00000021`. iced draws one shadow a box and no spread, so
/// a box behind the card draws the second one as black at 0.19, 8 px lower with a 29 px blur: within 3 levels of
/// Chromium's on every side but the first 4 px under the card, where it is 6 lighter.
fn menu_frame<'a>(p: &Palette, content: impl Into<El<'a>>, w: impl Into<Length>) -> iced::widget::Container<'a, UiMessage> {
    let shadow = |a: f32, y: f32, blur_radius: f32| Shadow { color: Color::BLACK.scale_alpha(a), offset: Vector::new(0.0, y), blur_radius };
    let (bg, edge) = (p.menu, p.menu_border);
    let card = container(content).width(w).style(move |_| container::Style {
        background: Some(bg.into()),
        border: border::rounded(6).color(edge).width(1),
        shadow: shadow(0.09, 2.0, 8.0),
        ..Default::default()
    });
    container(card).style(move |_| container::Style { border: border::rounded(6), shadow: shadow(0.19, 8.0, 29.0), ..Default::default() })
}

/// The height of a [`menu_rule`] between two menu rows, whose 1 px margins add to it.
const MENU_RULE: f32 = 10.0;

/// Desktop's `.menu-item.separator`: 5 px margins around its 0.5 px top and bottom borders, which Chromium draws a
/// device pixel each.
fn menu_rule<'a>(p: &Palette) -> El<'a> {
    let line = container(Space::new()).width(Fill).height(2).style(fill_box(Color { a: 0.1, ..p.strong }, 0.0));
    container(line).padding([4, 8]).into()
}

fn icon_btn<'a>(p: &Palette, c: char, size: f32, frame: f32, color: Color, msg: UiMessage) -> El<'a> {
    ghost_btn(p, ic(c, size).color(color), frame, msg)
}

/// A ghost button of `icon` in the middle of a `frame` px square.
fn ghost_btn<'a>(p: &Palette, icon: impl Into<El<'a>>, frame: f32, msg: UiMessage) -> El<'a> {
    button(container(icon).center(frame)).padding(0).style(ghost(p, 8.0)).on_press(msg).into()
}

/// Desktop's `remove-btn`: its `remove` icon, a gray disc with a white cross in both themes, 20 px over the top right
/// corner of a composer attachment and 4 px past it.
fn removable<'a>(item: impl Into<El<'a>>, msg: UiMessage) -> El<'a> {
    let close = button(svg(REMOVE.clone()).width(20).height(20)).padding(0).style(btn_style([CLEAR; 3], [CLEAR; 3], 10.0));
    let item = container(item).padding(Padding::ZERO.top(5.0).right(5.0));
    stack![item, row![Space::new().width(Fill), close.on_press(msg)].padding(Padding::ZERO.top(1.0).right(1.0))].width(Shrink).into()
}

/// Desktop's `Ng`: an unread count, at most "999+".
fn unread_label(n: usize) -> String {
    if n > 999 {
        "999+".into()
    } else {
        n.to_string()
    }
}

fn count_badge<'a>(c: &Chat, bg: Color, fg: Color, h: f32) -> El<'a> {
    let n = if c.unread_count > 0 { unread_label(c.unread_count as usize) } else { String::new() };
    count_pill(n, c.unread_mentions > 0, (bg, fg), h)
}

/// Desktop's unread counts (`.unreadCount`, `.activityIndicator`, `.pillCount`): `h` high and at least as wide, with
/// 4 px sides, the 12 px AtSign of mentions 2 px before the count, and tabular figures.
fn count_pill<'a>(n: String, mention: bool, (bg, fg): (Color, Color), h: f32) -> El<'a> {
    let face = tabular(Weight::Semibold);
    let w = (text_width(&n, 10.0, face) + if mention { 14.0 } else { 0.0 } + 8.0).max(h);
    let at = mention.then(|| ic(icon::AT_SIGN, 10.0).color(fg));
    let body = row![].push(at).push(t(n, 10.0, face).color(fg)).spacing(2).align_y(Center);
    container(body).center_x(w).center_y(h).style(fill_box(bg, h / 2.0)).into()
}

fn closable_head<'a>(p: &Palette, title: &str, size: f32, msg: UiMessage) -> El<'a> {
    row![semi(title.to_string(), size).color(p.strong), Space::new().width(Fill), icon_btn(p, icon::CLOSE, 14.0, 26.0, p.sub, msg)]
        .align_y(Center)
        .into()
}

fn ago(ms: u64) -> String {
    let secs = (now_unix_secs() - (ms / 1000) as i64).max(0) as f64;
    let units = [(60.0, 60.0, "m"), (3600.0, 24.0, "h"), (86400.0, 30.0, "d"), (2_592_000.0, 12.0, "mo")];
    if secs < 60.0 {
        return "now".into();
    }
    let (size, unit) = units.iter().find(|(size, max, _)| secs / size < *max).map_or((31_536_000.0, "y"), |u| (u.0, u.2));
    format!("{}{unit} ago", (secs / size).round())
}

fn divider<'a>(color: Color, left: f32) -> El<'a> {
    container(container(Space::new()).width(Fill).height(1).style(fill_box(color, 0.0))).padding(Padding::ZERO.left(left)).into()
}

/// Desktop's `Dh`: the label colors, top to bottom.
const LABEL_COLORS: [(u32, u32); 12] = [
    (0x7E61F2, 0x5634DE),
    (0xA791FF, 0x7D67D5),
    (0xF86FDB, 0xD833CA),
    (0xEF939E, 0xDF6F7C),
    (0xFF4658, 0xEE1F34),
    (0xFA6533, 0xDE4B19),
    (0xFFE500, 0xD99C00),
    (0xB4FB44, 0x6BAD16),
    (0x6FE582, 0x45A654),
    (0x42C6B8, 0x239084),
    (0x29B0E1, 0x0A81AC),
    (0x5583FC, 0x1E54E1),
];

/// Desktop's `fD`: the Material icons by name, which labels and action buttons show. Each icon keeps the middle
/// `share` of its view box, as a box that clips the icon drawn larger.
fn material_icons(share: f32) -> HashMap<&'static str, svg::Handle> {
    let icon = |line: &'static str| {
        let [name, view, d] = line.split('\t').collect::<Vec<_>>()[..] else { panic!("a Material icon line") };
        let box_of = view.split(' ').map(|v| v.parse::<f32>().expect("a view box number")).collect::<Vec<_>>();
        let [x, y, w, h] = box_of[..] else { panic!("a view box") };
        let (x, y, w, h) = (x + w * (1.0 - share) / 2.0, y + h * (1.0 - share) / 2.0, w * share, h * share);
        (name, path_icon(&format!("{x} {y} {w} {h}"), d))
    };
    include_str!("../assets/material_icons.tsv").lines().map(icon).collect()
}

/// Desktop's Material icons by name, with their whole view box.
static MATERIAL: std::sync::LazyLock<HashMap<&str, svg::Handle>> = std::sync::LazyLock::new(|| material_icons(1.0));

/// Desktop's `PlatformIcon`: `icon` drawn at its inline `scale(1.2)` and clipped at its box
/// (`.materialIcon { overflow: hidden }`). A glyph of the icons font keeps the text color around it.
fn platform<'a>(icon: impl Into<El<'a>>) -> El<'a> {
    crate::lift::clip(icon, 1.2).into()
}

/// Desktop's `PlatformIcon` of a Material icon: a `size` px box.
fn material<'a>(name: &str, size: f32, color: Color) -> El<'a> {
    platform(tinted(&MATERIAL[name], size, color))
}

/// Desktop's `yD`: the label icons by id, in the order of the picker.
static LABEL_ICONS: std::sync::LazyLock<Vec<(&str, svg::Handle)>> = std::sync::LazyLock::new(|| {
    let icon = |line: &'static str| {
        let (id, name) = line.split_once('\t').expect("a label icon line");
        (id, MATERIAL[name].clone())
    };
    include_str!("../assets/label_icons.tsv").lines().map(icon).collect()
});

/// Desktop's `LabelSpaceIcon`: the label color with its icon, or the icon alone.
fn label_icon<'a>(l: &Label, size: f32, fg: Color) -> El<'a> {
    label_tile(l, size, (size * 20.0 / 28.0).round(), 8.0, fg)
}

/// Desktop's `LabelIconTile`: the icon of a label, `glyph` pixels high, on a tile of the label color.
fn label_tile<'a>(l: &Label, size: f32, glyph: f32, radius: f32, fg: Color) -> El<'a> {
    let fill = label_fill(l.color);
    let glyph = (l.icon.is_some() || fill.is_none())
        .then(|| label_glyph(l.icon.as_deref().unwrap_or(DEFAULT_LABEL_ICON)))
        .flatten()
        .map(|h| tinted(h, glyph, if fill.is_some() { Color::WHITE } else { fg }));
    let style = move |_: &Theme| container::Style { background: fill, border: border::rounded(radius), ..Default::default() };
    container(glyph).center(size).style(style).into()
}

/// Desktop's grouped rows on the secondary container, with 0.5px rules between them.
fn grouped_rows<'a>(p: &Palette, rows: Vec<El<'a>>) -> El<'a> {
    let rule = p.prefs_border;
    let mut col = column![];
    for (i, r) in rows.into_iter().enumerate() {
        if i > 0 {
            col = col.push(container(Space::new()).width(Fill).height(0.5).style(fill_box(rule, 0.0)));
        }
        col = col.push(r);
    }
    container(col).width(Fill).clip(true).style(fill_box(p.chip, 8.0)).into()
}

/// `ls` is Desktop's `--letter-spacing` of the initials, which their `margin-right` takes back. The avatar is drawn at
/// `alpha`.
fn avatar<'a>(name: &str, size: f32, ls: f32, alpha: f32, p: &Palette) -> El<'a> {
    let Some(label) = initials(name) else {
        let shade = fill_box(Color { a: 0.1 * alpha, ..p.strong }, size / 2.0);
        return container(svg(EYES.clone()).width(size).height(size).opacity(alpha)).style(shade).into();
    };
    let &(bottom, top) = pick(name, &AVATAR_GRADIENTS);
    let (top, bottom) = (hex(top).scale_alpha(alpha), hex(bottom).scale_alpha(alpha));
    let g = Linear::new(Radians(std::f32::consts::PI)).add_stop(0.0, top).add_stop(1.0, bottom);
    // Desktop's `DefaultAvatar` circle is a `.redacted-region` wherever it shows.
    let font = crate::style::region(true, || crate::style::redact(spaced(crate::style::initials_font(), ls / (size * 0.5))));
    // `font-size: 50cqw` of the circle.
    let label = iced::widget::text(label).size(size * 0.5).line_height(1.0).font(font).color(Color::WHITE.scale_alpha(alpha));
    container(container(label).padding(Padding::ZERO.left(ls)))
        .center(size)
        .style(move |_: &Theme| container::Style {
            background: Some(Background::Gradient(Gradient::Linear(g))),
            border: border::rounded(size / 2.0),
            ..Default::default()
        })
        .into()
}

/// The frames of an avatar, each cut to a 96 px circle. Like Desktop's avatar thumbnail, an animated GIF, PNG or
/// WebP keeps its frames, at most [`AVATAR_FRAMES`] of them: a longer one keeps every second frame, or third, with
/// their delays added up, so that it plays as long.
fn round_avatar(bytes: &[u8]) -> Result<Frames, String> {
    const S: u32 = 96;
    let round = |img: ::image::DynamicImage| {
        let mut px = img.resize_to_fill(S, S, ::image::imageops::FilterType::Triangle).into_rgba8();
        let r = S as f32 / 2.0;
        for (x, y, p) in px.enumerate_pixels_mut() {
            let d = (x as f32 + 0.5 - r).hypot(y as f32 + 0.5 - r);
            p[3] = (f32::from(p[3]) * (r - d + 0.5).clamp(0.0, 1.0)) as u8;
        }
        image::Handle::from_rgba(S, S, px.into_raw())
    };
    let Some(frames) = media_view::animation(bytes) else {
        return Ok(Frames::from([(round(beeper_core::media::decode_upright(bytes)?), 0)]));
    };
    let frames = frames?;
    let step = frames.len().div_ceil(AVATAR_FRAMES);
    let mut kept: Vec<(image::Handle, u128)> = Vec::new();
    for (i, (px, ms)) in frames.into_iter().enumerate() {
        match kept.last_mut().filter(|_| i % step != 0) {
            Some(last) => last.1 += ms,
            None => kept.push((round(::image::DynamicImage::ImageRgba8(px)), ms)),
        }
    }
    Ok(kept.into())
}

/// The most frames that an animated avatar keeps: 36 KB each at 96 px.
const AVATAR_FRAMES: usize = 120;

/// Image frames with their delays in milliseconds; a still image has one frame.
pub type Frames = anim::Frames;
type Png = (Vec<u8>, (u32, u32));

/// Desktop's `queuedPendingMessages`: the sends of a chat that wait for "Allow undo send", and the composer to
/// restore on undo.
struct Queued {
    chat: String,
    /// The chat of the sends: the member chat that a merged chat sends to.
    to: String,
    due: i64,
    sends: Vec<(String, Outgoing)>,
    text: String,
    reply_to: Option<String>,
    files: Vec<PendingMedia>,
}

#[derive(Clone, Default)]
pub struct PendingMedia {
    pub bytes: Vec<u8>,
    pub name: String,
    pub mime: String,
    pub is_gif: bool,
    pub size: (u32, u32),
    pub frames: Frames,
    /// The length in seconds of a video or an audio file.
    pub duration: Option<f64>,
    /// Desktop's `stickerPackImage` of a sticker from the sticker picker.
    pub sticker: Option<Box<Sticker>>,
}

/// Lodash's `truncate` with the default omission: at most `n` characters, and "..." at the end when it cuts.
fn truncate(s: String, n: usize) -> String {
    match s.chars().count() > n {
        true => s.chars().take(n - 3).collect::<String>() + "...",
        false => s,
    }
}

/// The links that Desktop previews in the composer.
/// The links of `text`, as Desktop's linkify finds them.
fn text_urls(text: &str) -> Vec<String> {
    linkify::links(text).into_iter().map(|(_, href)| href).collect()
}

/// JavaScript's `encodeURIComponent`, which Desktop uses for chat links.
fn encode_uri_component(s: &str) -> String {
    s.bytes().fold(String::new(), |mut out, b| {
        match b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            true => out.push(b as char),
            false => out.push_str(&format!("%{b:02X}")),
        }
        out
    })
}

/// What a paste gives: Desktop's `clipboardData.files` (the copied files, or a copied image), or else the text.
#[derive(Debug, Clone)]
pub enum Clip {
    Files(Vec<std::path::PathBuf>),
    Image(Png),
    Text,
}

/// Whether arboard's `error` leaves the paste to iced's clipboard, which pastes the text if there is one. arboard reads
/// the clipboard through X11 on GNOME, whose compositor has no data-control protocol, so on a Wayland session without
/// Xwayland it reaches no clipboard at all, where iced, which speaks Wayland, still pastes the text like Desktop.
fn paste_text_instead(error: &arboard::Error) -> bool {
    matches!(error, arboard::Error::ContentNotAvailable | arboard::Error::ClipboardNotSupported | arboard::Error::Unknown { .. })
}

async fn clipboard_paste() -> Result<Clip, String> {
    let read = || {
        let mut c = match arboard::Clipboard::new() {
            Err(e) if paste_text_instead(&e) => return Ok(Clip::Text),
            c => c.map_err(|e| format!("Could not read the clipboard: {e}"))?,
        };
        // The `text/uri-list` of a file manager. iced's X11 clipboard answers every target with its text, which
        // has no `file://` lines.
        if let Some(files) = c.get().file_list().ok().filter(|f| !f.is_empty()) {
            return Ok(Clip::Files(files));
        }
        let img = match c.get_image() {
            Err(e) if paste_text_instead(&e) => return Ok(Clip::Text),
            r => r.map_err(|e| format!("Could not read the clipboard: {e}"))?,
        };
        let size = (u32::try_from(img.width).unwrap(), u32::try_from(img.height).unwrap());
        let px = ::image::RgbaImage::from_raw(size.0, size.1, img.bytes.into_owned()).expect("arboard gives RGBA");
        let mut png = Vec::new();
        px.write_to(&mut std::io::Cursor::new(&mut png), ::image::ImageFormat::Png).expect("encode PNG");
        Ok(Clip::Image((png, size)))
    };
    tokio::task::spawn_blocking(read).await.expect("clipboard task")
}

/// Desktop's `GroupAvatar` people: the `activeParticipants` (without the members that left) other than the user, in
/// Desktop's order (`J_e`), all of them up to five, else the first four and the count of the rest. A direct chat
/// shows the first one.
fn faces_of(users: &[User], group: bool) -> (Vec<&User>, usize) {
    let mut others: Vec<&User> = users.iter().filter(|u| u.is_self != Some(true) && u.has_exited != Some(true)).collect();
    others.sort_by(|a, b| member_order(a, b));
    let more = if group && others.len() > 5 { others.len() - 4 } else { 0 };
    let shown = if group { others.len() - more } else { others.len().min(1) };
    (others.into_iter().take(shown).collect(), more)
}

/// Desktop's `canEditGroup`: a group whose name, avatar or description the user can change.
fn can_edit_group(c: &Chat) -> bool {
    c.chat_type == "group" && c.edits != 0
}

fn network_bot(chat: &Chat, user_id: &str) -> bool {
    chat.participants.items.iter().any(|u| u.id == user_id && u.is_network_bot == Some(true))
}

/// Desktop's `pendingMessages`: a message of this device that the homeserver did not take yet. The demo has no
/// homeserver.
fn pending(st: &BeeperStore, m: &Message) -> bool {
    !st.config.demo && m.id.starts_with("msg_") && !st.sent.contains_key(&m.id)
}

/// The people other than you and the sender who saw the message.
fn seen_by(st: &BeeperStore, m: &Message) -> usize {
    m.seen.keys().filter(|u| !st.is_me(u) && **u != m.sender_id).count()
}

/// The tooltip of Desktop's `getReadIcon` in the chat list: "Sent", "Seen", or "Seen by %1$d of %2$d" in a group.
/// A pending message has no tooltip.
fn receipt_tip(st: &BeeperStore, c: &Chat, m: &Message) -> Option<String> {
    if pending(st, m) {
        return None;
    }
    let total = c.participants.items.iter().filter(|u| !st.is_me(&u.id) && u.id != m.sender_id).count();
    Some(match seen_by(st, m) {
        0 => tr("Sent").into(),
        n if total > 1 => trf("Seen by %1$d of %2$d", &[&n, &total]),
        _ => tr("Seen").into(),
    })
}

/// Desktop's `Iot`: the columns of the pinned grid for `n` pins. A column is at least 80px wide, there are at most 6,
/// and the rows get the same number of pins.
fn pin_columns(width: f32, n: usize) -> usize {
    let most = ((width / 80.0) as usize).min(n).clamp(1, 6);
    n.max(1).div_ceil(n.max(1).div_ceil(most))
}

/// Desktop's `canStartEditMessage`: an own text message, or an own message of one file whose caption the chat edits.
fn editable(m: &Message, chat: &Chat) -> bool {
    if m.is_sender != Some(true) || !chat.messages.edit {
        return false;
    }
    let kind = m.message_type.as_deref().unwrap_or("TEXT");
    match &m.attachments[..] {
        [] => kind == "TEXT",
        [a] if matches!(kind, "IMAGE" | "VIDEO" | "AUDIO" | "VOICE" | "FILE") && m.unresolved_media.is_none() => {
            let voice = a.is_voice_note == Some(true) || kind == "VOICE";
            let mime = a.mime_type.as_deref().unwrap_or_default();
            beeper_core::media::takes_caption(&chat.file, mime, a.is_gif == Some(true), voice)
        }
        _ => false,
    }
}

/// Desktop's `canEditMessage`: the edit window of the network is still open.
fn edit_open(m: &Message, rules: MessageRules) -> bool {
    m.is_deleted != Some(true) && MessageRules::young(rules.edit_max_age, &m.timestamp)
}

/// Desktop's pending `ContactAttachment`: the avatar, the name or the organization, and the first phone number and
/// email with the count of the others.
/// Desktop's `Wfe` contact card of a vCard: the 32 px avatar, the name and the organization, then `limit` of its phone
/// numbers and of its emails through `entry` (`true` for a phone number), with "+ %d more" after them.
pub(crate) fn contact_card<'a>(
    p: &Palette, c: &VCard, fg: Color, limit: usize, entry: &dyn Fn(bool, &str) -> El<'a>,
) -> Column<'a, UiMessage> {
    // `.contact-attachment-meta` and `-org` are 12 px, `-name` and `-org.no-name` 14 px, and its `h4` 12 px.
    let line = |s: String| crate::style::fixed(s, 12.0, Weight::Normal).line_height(lh(16.0)).color(fg);
    let medium = |s: String| crate::style::fixed(s, 14.0, Weight::Medium).color(fg);
    let mut meta = Column::new().push((!c.name.is_empty()).then(|| medium(c.name.clone())));
    if let Some(org) = &c.org {
        meta = meta.push(match c.name.is_empty() {
            true => El::from(medium(org.clone())),
            false => container(line(org.clone())).padding(Padding::ZERO.top(4.0)).into(),
        });
    }
    let list = |items: &[String], title: String, more: &'static str, phone: bool| {
        let head = crate::style::fixed(title, 12.0, Weight::Semibold).line_height(lh(16.0)).color(fg);
        let rest = items.len().saturating_sub(limit);
        let more = (rest > 0).then(|| line(trn(more, more, rest, &[&rest])));
        let col = column![container(head).padding(Padding::ZERO.top(6.0).bottom(4.0))];
        let shown = items.iter().take(limit).map(|i| entry(phone, i));
        (!items.is_empty()).then(|| col.extend(shown).push(more))
    };
    let n = c.phones.len();
    let phones = list(&c.phones, trn("Phone Number", "Phone Numbers", n, &[]), "+ %d more", true);
    let emails = list(&c.emails, trn("Email", "Emails", c.emails.len(), &[]), " + %d more", false);
    let details = row![avatar(&c.name, 32.0, 0.0, 1.0, p), meta.push(phones).push(emails)].spacing(8);
    column![details, Space::new().width(180)]
}

fn preview_sender<'a>(chat: &'a Chat, m: &Message) -> Option<&'a User> {
    // Desktop's `getLastParticipantName` names no one on an action, like a member change.
    let shown = (chat.chat_type == "group" || network_bot(chat, &m.sender_id))
        && m.is_sender != Some(true)
        && !m.silent()
        && m.message_type.as_deref() != Some("REACTION");
    chat.participants.items.iter().find(|u| shown && u.id == m.sender_id)
}

/// The 2 px cutouts around a 12 or 16 px avatar badge, clipped at their right and bottom where no avatar is: Desktop's
/// `jd` circle around a gray badge, and its `su` square with 8 px corners around a colored one.
static BADGE_RINGS: std::sync::LazyLock<[[svg::Handle; 2]; 2]> = std::sync::LazyLock::new(|| {
    [false, true].map(|colored| {
        [12, 16].map(|b| {
            let (s, w, r) = (b + 2, b + 4, if colored { 8 } else { b / 2 + 2 });
            let ring = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {s} {s}"><rect width="{w}" height="{w}" rx="{r}" fill="currentColor"/></svg>"#
            );
            svg::Handle::from_memory(ring.into_bytes())
        })
    })
});

/// `ring` is the row color, which Desktop shows in a cutout of the avatar around the badge. A colored badge is the
/// brand tile with its 35 % corners (`BrandNetworkIcon`), a gray one a circle (`.is-badge`).
fn badged<'a>(inner: El<'a>, brand: &str, size: f32, badge: f32, mono: Option<&Palette>, ring: Color) -> El<'a> {
    let icon: El<'a> = match mono {
        None => svg(crate::style::brand_svg(brand)).width(badge).height(badge).into(),
        Some(p) => container(tinted(&crate::style::brand_badge(brand), badge, p.strong)).style(fill_box(p.chip, badge / 2.0)).into(),
    };
    let cutout = tinted(&BADGE_RINGS[usize::from(mono.is_none())][usize::from(badge > 12.0)], badge + 2.0, ring);
    let w = size + badge / 8.0;
    let corner = |e: El<'a>| container(e).width(w).height(size).align_right(w).align_bottom(size);
    stack![container(inner), corner(cutout), corner(icon)].width(w).height(size).into()
}

fn slider_style(p: &Palette) -> impl Fn(&Theme, slider::Status) -> slider::Style + use<> {
    let (fill, track, edge) = (p.range, p.range_track, p.range_edge);
    move |_, _| slider::Style {
        rail: slider::Rail {
            backgrounds: (fill.into(), track.into()),
            width: 8.0,
            border: iced::Border { color: edge, width: 1.0, radius: 4.0.into() },
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius: 8.0 },
            background: fill.into(),
            border_width: 0.0,
            border_color: CLEAR,
        },
    }
}

fn toggle<'a>(p: &Palette, on: bool, msg: Option<UiMessage>) -> El<'a> {
    toggle_faded(p, on, msg, 1.0)
}

fn toggle_faded<'a>(p: &Palette, on: bool, msg: Option<UiMessage>, alpha: f32) -> El<'a> {
    let colors = [p.toggle_off, p.main, p.toggle_off].map(|c| c.scale_alpha(alpha));
    button(toggle::toggle(on, colors)).bare(p.text).on_press_maybe(msg).into()
}

fn select<'a, T: ToString + PartialEq + Clone + 'a>(
    p: &Palette, options: impl std::borrow::Borrow<[T]> + 'a, selected: T, f: impl Fn(T) -> UiMessage + 'a,
) -> El<'a> {
    sized_select(p, options, selected, f, 11.0, Padding::from([4, 8]))
}

/// A select with the arrow of Chromium's native select over its right side.
fn sized_select<'a, T: ToString + PartialEq + Clone + 'a>(
    p: &Palette, options: impl std::borrow::Borrow<[T]> + 'a, selected: T, f: impl Fn(T) -> UiMessage + 'a, size: f32, pad: Padding,
) -> El<'a> {
    let list = pick_list(options, Some(selected), f)
        .text_size(rem(size))
        .text_line_height(Pixels(rem(16.0)))
        .font(fw(Weight::Semibold))
        .handle(pick_list::Handle::None)
        .padding(pad)
        .style(pick_style(p.chip, p.chip, p.strong, p.strong))
        .menu_style(pick_menu_style(p.elevated, p.selected, p.text, p.prefs_border));
    let chevron = container(tinted(&SELECT_ARROW, 10.0, p.strong)).align_right(Fill).center_y(Fill).padding([0, 8]);
    stack![list, chevron].into()
}

/// The bold arrow of Chromium's native select, which Desktop's Settings use.
/// A static icon from SVG bytes.
macro_rules! svg_static {
    ($name:ident, $svg:expr) => {
        static $name: std::sync::LazyLock<svg::Handle> = std::sync::LazyLock::new(|| svg::Handle::from_memory(&$svg[..]));
    };
}

// Desktop's `Link` icon (`be name="link"`) of a link preview's host.
svg_static!(LINK_ICON, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path d="M12.357 13.536 10 15.893q-1.223 1.222-2.946 1.222t-2.947-1.222q-1.222-1.224-1.222-2.947T4.107 10l2.357-2.357 1.179 1.179-2.357 2.357a2.4 2.4 0 0 0-.737 1.767q0 1.032.737 1.768.736.737 1.768.737 1.03 0 1.767-.737l2.358-2.357zm-4.125-.59-1.178-1.178 4.714-4.714 1.178 1.178zm5.304-.589-1.179-1.178 2.357-2.357a2.4 2.4 0 0 0 .737-1.768 2.4 2.4 0 0 0-.737-1.768 2.4 2.4 0 0 0-1.768-.737q-1.03 0-1.767.737L8.82 7.643 7.643 6.464 10 4.107q1.223-1.222 2.946-1.222t2.947 1.222q1.222 1.224 1.222 2.947T15.893 10z"/></svg>"##);
// Desktop's `ExternalLinkIcon`, after the network of Chat Info.
svg_static!(EXTERNAL_LINK, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><path d="M1 7L7 1M7 1V5.5M7 1H2.5" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/></svg>"##);
svg_static!(CHEVRON_LEFT, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="m15 18-6-6 6-6" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>"##);
// Feather's `ChevronRight` of Desktop's account rows (`AccountListItem-module__moreIcon`).
svg_static!(FEATHER_CHEVRON, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="m9 18 6-6-6-6" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>"##);
// Desktop's `CloudIcon` of an account on Beeper Cloud.
svg_static!(CLOUD_ICON, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 10"><path fill="currentColor" d="M2.88721 9.4458C2.31429 9.4458 1.81836 9.33122 1.39941 9.10205C0.984049 8.87646 0.663574 8.57031 0.437988 8.18359C0.215983 7.79688 0.10498 7.36182 0.10498 6.87842C0.10498 6.48812 0.180176 6.12826 0.330566 5.79883C0.484538 5.4694 0.699382 5.18652 0.975098 4.9502C1.25439 4.71029 1.58203 4.53304 1.95801 4.41846C2.01888 3.87061 2.16927 3.36572 2.40918 2.90381C2.64909 2.44189 2.95703 2.04085 3.33301 1.70068C3.71257 1.36051 4.14046 1.09733 4.6167 0.911133C5.09294 0.724935 5.59782 0.631836 6.13135 0.631836C6.9585 0.631836 7.69255 0.832357 8.3335 1.2334C8.97445 1.63086 9.47754 2.18945 9.84277 2.90918C10.3441 2.90918 10.806 2.99154 11.2285 3.15625C11.651 3.32096 12.0181 3.55192 12.3296 3.84912C12.6411 4.14274 12.8828 4.48828 13.0547 4.88574C13.2301 5.2832 13.3179 5.71468 13.3179 6.18018C13.3179 6.63851 13.2319 7.06641 13.0601 7.46387C12.8918 7.86133 12.6554 8.20866 12.3511 8.50586C12.0467 8.79948 11.6904 9.02865 11.2822 9.19336C10.8776 9.36165 10.439 9.4458 9.96631 9.4458H2.88721ZM2.89795 8.32861H9.98779C10.4103 8.32861 10.7863 8.23551 11.1157 8.04932C11.4487 7.86312 11.7119 7.61068 11.9053 7.29199C12.0986 6.96973 12.1953 6.60807 12.1953 6.20703C12.1953 5.79525 12.0933 5.42464 11.8892 5.09521C11.6886 4.76579 11.395 4.50618 11.0083 4.31641C10.6216 4.12663 10.1525 4.03174 9.60107 4.03174C9.4292 4.03174 9.29671 4.00488 9.20361 3.95117C9.11051 3.89746 9.02995 3.80078 8.96191 3.66113C8.75423 3.25293 8.50895 2.90739 8.22607 2.62451C7.9432 2.33805 7.6263 2.12142 7.27539 1.97461C6.92448 1.82422 6.54313 1.74902 6.13135 1.74902C5.72314 1.74902 5.34001 1.82422 4.98193 1.97461C4.62744 2.12142 4.31234 2.33447 4.03662 2.61377C3.76449 2.88949 3.54069 3.21712 3.36523 3.59668C3.19336 3.97266 3.08415 4.38802 3.0376 4.84277C3.01969 5.01823 2.97673 5.14535 2.90869 5.22412C2.84424 5.29932 2.73503 5.35661 2.58105 5.396C2.14062 5.51416 1.80404 5.70215 1.57129 5.95996C1.33854 6.21777 1.22217 6.53467 1.22217 6.91064C1.22217 7.1971 1.28841 7.44775 1.4209 7.6626C1.55339 7.87386 1.74495 8.03857 1.99561 8.15674C2.24626 8.27132 2.54704 8.32861 2.89795 8.32861Z"/></svg>"##);
svg_static!(TIMER, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path fill="currentColor" d="M6.5 1.553a.58.58 0 0 1-.426-.173A.57.57 0 0 1 5.9.954q0-.252.174-.427a.57.57 0 0 1 .425-.175q.251 0 .426.174A.57.57 0 0 1 7.1.952q0 .251-.173.426a.57.57 0 0 1-.425.175m0 8.1a.58.58 0 0 1-.426-.174.57.57 0 0 1-.175-.424q0-.252.174-.427a.57.57 0 0 1 .425-.175q.251 0 .426.174a.57.57 0 0 1 .175.425q0 .251-.173.426a.57.57 0 0 1-.425.175m2.1-6.3a.58.58 0 0 1-.426-.174A.57.57 0 0 1 8 2.756q0-.252.174-.427a.57.57 0 0 1 .425-.175q.251 0 .426.174a.57.57 0 0 1 .175.425q0 .251-.173.426a.57.57 0 0 1-.425.175m0 4.5a.58.58 0 0 1-.426-.173A.57.57 0 0 1 8 7.255q0-.252.174-.427a.57.57 0 0 1 .425-.175q.251 0 .426.174a.57.57 0 0 1 .175.425q0 .251-.173.426a.57.57 0 0 1-.425.175m.6-2.25a.58.58 0 0 1-.426-.173.57.57 0 0 1-.175-.425q0-.252.174-.427a.57.57 0 0 1 .425-.175q.251 0 .426.174a.57.57 0 0 1 .175.425q0 .251-.173.426a.57.57 0 0 1-.425.175M5 9.803a4.7 4.7 0 0 1-1.866-.375 4.84 4.84 0 0 1-2.56-2.562A4.7 4.7 0 0 1 .2 4.997q0-.993.375-1.863A4.86 4.86 0 0 1 3.134.578 4.7 4.7 0 0 1 5 .203v.9q-1.625 0-2.762 1.138T1.099 5.003t1.138 2.763 2.762 1.137zm1.674-2.675L4.55 5.003v-3h.9v2.625l1.863 1.863z"/></svg>"##);
svg_static!(CALL, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path fill="currentColor" d="M16.193 17.842q-2.605 0-5.146-1.136t-4.625-3.218q-2.083-2.084-3.219-4.625T2.068 3.717q0-.375.25-.625a.85.85 0 0 1 .625-.25h3.375q.292 0 .52.198a.76.76 0 0 1 .272.468l.541 2.917q.042.333-.02.563a.9.9 0 0 1-.23.395l-2.02 2.042q.416.77.989 1.49.573.718 1.26 1.385.645.646 1.355 1.198.708.552 1.5 1.01l1.958-1.958q.187-.188.49-.281.301-.094.593-.052l2.875.583a.97.97 0 0 1 .48.302.73.73 0 0 1 .187.49v3.375q0 .375-.25.625a.85.85 0 0 1-.625.25"/></svg>"##);
svg_static!(ADD_ACCOUNT, include_bytes!("../assets/add_account.svg"));
// Desktop's `CircleInfoIcon` of the Chat Info toggle.
svg_static!(INFO_CIRCLE, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path fill="currentColor" d="M9.167 14.164h1.667v-5H9.167zm.833-6.667q.354 0 .594-.24.24-.239.24-.593t-.24-.594A.8.8 0 0 0 10 5.83a.8.8 0 0 0-.594.24.8.8 0 0 0-.24.594q0 .354.24.594.24.24.594.24m0 10.834a8.1 8.1 0 0 1-3.25-.657 8.4 8.4 0 0 1-2.646-1.78 8.4 8.4 0 0 1-1.78-2.647A8.1 8.1 0 0 1 1.666 10q0-1.729.656-3.25a8.4 8.4 0 0 1 1.781-2.646 8.4 8.4 0 0 1 2.646-1.781A8.1 8.1 0 0 1 10 1.664q1.73 0 3.25.656a8.4 8.4 0 0 1 2.646 1.781 8.4 8.4 0 0 1 1.781 2.646q.656 1.52.656 3.25t-.656 3.25a8.4 8.4 0 0 1-1.781 2.646 8.4 8.4 0 0 1-2.646 1.781 8.1 8.1 0 0 1-3.25.657m0-1.667q2.79 0 4.729-1.937Q16.667 12.79 16.667 10t-1.938-4.729T10 3.331 5.271 5.27 3.334 10t1.937 4.73T10 16.663"/></svg>"##);
// Desktop's `CancelIcon` of the Cancel of a hotkey that records.
svg_static!(CANCEL_ICON, br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="2 2 20 20"><path fill-rule="evenodd" d="M12,2 C17.5228475,2 22,6.4771525 22,12 C22,17.5228475 17.5228475,22 12,22 C6.4771525,22 2,17.5228475 2,12 C2,6.4771525 6.4771525,2 12,2 Z M7.91292316,7.06958487 C7.67738855,6.94790666 7.38076202,6.98580608 7.18328427,7.18328328 C6.93890557,7.42766131 6.93890519,7.82387677 7.18328343,8.06825527 L7.18328343,8.06825527 L11.1150649,11.9994827 L7.18328512,15.931743 L7.12269521,16.0019279 C6.9409254,16.2469049 6.96112098,16.5945523 7.18328259,16.816715 C7.42766036,17.061094 7.82387614,17.0610951 8.06825531,16.8167176 L8.06825531,16.8167176 L11.9994869,12.8839038 L15.9317434,16.8167163 L16.0019285,16.877306 C16.2469063,17.0590749 16.5945539,17.0388784 16.8167161,16.8167163 C17.0610946,16.572338 17.0610946,16.1761226 16.8167161,15.9317443 L16.8167161,15.9317443 L12.8839088,11.9994827 L16.8167178,8.068254 L16.8773073,7.99806875 C17.0590754,7.75309049 17.0388776,7.40544323 16.8167145,7.18328201 C16.5723351,6.93890468 16.1761193,6.93890619 15.9317417,7.18328539 L15.9317417,7.18328539 L11.9994869,11.1150615 L8.068257,7.18328412 L7.99807198,7.1226944 Z"/></svg>"#);
// Desktop's `undo` icon of the Revert button of a hotkey.
svg_static!(REVERT, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512"><path d="M212.333 224.333H12c-6.627 0-12-5.373-12-12V12C0 5.373 5.373 0 12 0h48c6.627 0 12 5.373 12 12v78.112C117.773 39.279 184.26 7.47 258.175 8.007c136.906.994 246.448 111.623 246.157 248.532C504.041 393.258 393.12 504 256.333 504c-64.089 0-122.496-24.313-166.51-64.215-5.099-4.622-5.334-12.554-.467-17.42l33.967-33.967c4.474-4.474 11.662-4.717 16.401-.525C170.76 415.336 211.58 432 256.333 432c97.268 0 176-78.716 176-176 0-97.267-78.716-176-176-176-58.496 0-110.28 28.476-142.274 72.333h98.274c6.627 0 12 5.373 12 12v48c0 6.627-5.373 12-12 12z"/></svg>"##);
svg_static!(CLAUDE_LOGO, include_bytes!("../assets/integrations/claude.svg"));
svg_static!(ERROR_CIRCLE, include_bytes!("../assets/settings/error_circle.svg"));
svg_static!(CURSOR_LOGO, include_bytes!("../assets/integrations/cursor.svg"));
svg_static!(VSCODE_LOGO, include_bytes!("../assets/integrations/vscode.svg"));
svg_static!(COPY_ICON, include_bytes!("../assets/integrations/copy.svg"));
svg_static!(COPIED_ICON, include_bytes!("../assets/integrations/done.svg"));
svg_static!(ADD_ICON, include_bytes!("../assets/integrations/add.svg"));

/// date-fns `formatDistance` in English, as Desktop shows the age and the expiry of a connection.
fn distance(ms: i64) -> String {
    let n = |v: i64, unit: &str| format!("{v} {unit}{}", if v == 1 { "" } else { "s" });
    let m = (ms.abs() as f64 / 60_000.0).round() as i64;
    let months = (m as f64 / 43_200.0).round() as i64;
    match m {
        0 => "less than a minute".into(),
        1 => "1 minute".into(),
        2..45 => n(m, "minute"),
        45..90 => "about 1 hour".into(),
        90..1440 => format!("about {}", n((m as f64 / 60.0).round() as i64, "hour")),
        1440..2520 => "1 day".into(),
        2520..43_200 => n((m as f64 / 1440.0).round() as i64, "day"),
        43_200..86_400 => format!("about {}", n(months, "month")),
        _ if months < 12 => n(months, "month"),
        _ => {
            let (years, rest) = (months / 12, months % 12);
            match rest {
                0..3 => format!("about {}", n(years, "year")),
                3..9 => format!("over {}", n(years, "year")),
                _ => format!("almost {}", n(years + 1, "year")),
            }
        }
    }
}

// Desktop's `FullScreenClose` icon of the zoomed Chat Info avatar.
svg_static!(FULL_SCREEN_CLOSE, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M6 18 18 6M6 6l12 12" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>"##);
svg_static!(SELECT_ARROW, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d="M1 3.25 5 7.25 9 3.25" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>"##);

/// Desktop's "Feedback?" button, which opens the feedback form.
fn feedback_btn<'a>(p: &Palette) -> El<'a> {
    let rim = Color { a: 0.1, ..p.strong };
    // `.feedback-widget .feedback-btn`: 4 px by 8 px around its text in rem, inside a 1 px border.
    button(txt(tr("Feedback?"), 11.0))
        .padding([5, 9])
        .style(bordered_btn([p.card, p.hover, p.card], [Color { a: 0.9, ..rim }; 3], rim, 1.0, 4.0))
        .on_press(UiMessage::OpenQuickLook("Feedback".into(), FEEDBACK.into()))
        .into()
}

fn pill_btn<'a>(p: &Palette, label: impl ToString, msg: UiMessage) -> El<'a> {
    let label = txt(label.to_string(), 13.0).line_height(1.0).wrapping(iced::widget::text::Wrapping::None);
    button(label).padding([4, 6]).style(pill_style(p)).on_press(msg).into()
}

fn pill_style(p: &Palette) -> impl Fn(&Theme, button::Status) -> button::Style + use<> {
    bordered_btn([p.button; 3], [p.strong; 3], p.button_border, 1.0, 6.0)
}

/// Desktop's `.styled-inputs input`.
fn outline_input(p: &Palette) -> impl Fn(&Theme, text_input::Status) -> text_input::Style + use<> {
    let (edge, text, muted, accent) = (p.border_neutrals, p.text, p.muted, p.accent);
    move |_, _| text_input::Style {
        background: CLEAR.into(),
        border: iced::Border { color: edge, width: 1.0, radius: 6.0.into() },
        icon: muted,
        placeholder: muted,
        value: text,
        selection: accent.scale_alpha(0.45),
    }
}

/// The groups of `items` in the order of their first item, as Desktop's `groupBy` gives them.
fn first_groups<T>(items: &[T], group: impl Fn(&T) -> &'static str) -> Vec<&'static str> {
    items.iter().map(group).fold(Vec::new(), |mut v, g| {
        if !v.contains(&g) {
            v.push(g);
        }
        v
    })
}

/// Desktop's compact `PlusPill` of a plan, and its width.
fn plan_pill<'a>(p: &Palette, plan: Plan) -> (El<'a>, f32) {
    let (symbol, name) = match plan {
        Plan::Free => (None, "Free"),
        Plan::Plus => (Some("+"), "Plus"),
        Plan::PlusPlus => (Some("++"), "PlusPlus"),
    };
    let w = text_width(name, 10.0, Weight::Semibold) + symbol.map_or(0.0, |s| text_width(s, 12.0, Weight::Semibold) + 2.0) + 12.0;
    let symbol = symbol.map(|s| semi(s, 12.0).line_height(1.0).color(p.strong));
    let label = row![].push(symbol).push(semi(name, 10.0).color(p.strong)).spacing(2).align_y(Center);
    (container(label).padding([4, 6]).style(fill_box(p.chip, 25.0)).into(), w)
}

fn badge<'a>(p: &Palette, b: prefs::Badge) -> El<'a> {
    match b {
        prefs::Badge::Plus => {
            let label = row![semi("+", 12.0).line_height(1.0), semi("Plus", 10.0)];
            container(label.spacing(2).align_y(Center).padding([4, 6])).style(fill_box(p.chip, 25.0)).into()
        }
        prefs::Badge::Labs => {
            // `.tag` is 12 px.
            let tag = crate::style::fixed("🧪 Labs", 12.0, Weight::Normal).color(p.strong);
            container(tag).padding([1, 4]).style(fill_box(p.strong.scale_alpha(0.1), 4.0)).into()
        }
        prefs::Badge::PlusLabs => row![badge(p, prefs::Badge::Plus), badge(p, prefs::Badge::Labs)].spacing(6).align_y(Center).into(),
    }
}

const THEME_WINDOW: &str = r##"<rect x="10" y="7" width="76" height="47" rx="4" fill="WIN"/><circle cx="15" cy="12" r="1.4" fill="#ff5f57"/><circle cx="19.5" cy="12" r="1.4" fill="#febc2e"/><circle cx="24" cy="12" r="1.4" fill="#28c840"/><rect x="36" y="16" width="24" height="3" rx="1.5" fill="LINE"/><rect x="14" y="23" width="68" height="2" rx="1" fill="LINE"/><rect x="14" y="28" width="68" height="11" rx="2.5" fill="#0d4ffb"/><circle cx="19.5" cy="33.5" r="3" fill="#fff"/><rect x="25" y="31" width="28" height="1.8" rx=".9" fill="#fff"/><rect x="25" y="34.6" width="48" height="1.5" rx=".75" fill="#bcd2ff"/><rect x="14" y="43" width="68" height="2" rx="1" fill="LINE"/><rect x="14" y="48" width="48" height="2" rx="1" fill="LINE"/>"##;

// Desktop's `new_set` icon of the New Label button.
svg_static!(NEW_LABEL, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path fill="currentColor" d="M4.3 13.953q-1.15 0-1.729-.564-.57-.571-.571-1.706V4.27q0-1.136.571-1.7Q3.15 2.001 4.3 2h7.353q1.143 0 1.714.571.579.572.579 1.7v1.67h-1.18V4.335q0-.57-.3-.864-.292-.293-.835-.293H4.314q-.55 0-.842.293c-.292.293-.293.484-.293.864v7.28q0 .573.293.865t.842.293h1.839v1.18zm3.552 3.391q-1.15 0-1.728-.571-.572-.564-.572-1.7V7.663q0-1.136.572-1.7.578-.57 1.728-.57h7.354q1.142 0 1.713.57.579.572.579 1.7v7.412q0 1.128-.579 1.699-.57.57-1.713.571zm.015-1.179h7.317q.541 0 .835-.293.3-.293.3-.864v-7.28q0-.572-.3-.865-.294-.293-.835-.293H7.867q-.55 0-.843.293-.293.294-.293.865v7.28q0 .57.293.864.293.293.843.293m4.277-2.036a.62.62 0 0 1-.176.454.6.6 0 0 1-.447.169.59.59 0 0 1-.432-.169.63.63 0 0 1-.168-.454V8.592a.63.63 0 0 1 .168-.454.57.57 0 0 1 .432-.176.6.6 0 0 1 .623.63zm-3.376-2.16a.63.63 0 0 1-.455-.17.57.57 0 0 1-.175-.431q0-.279.168-.447a.62.62 0 0 1 .462-.176h5.537a.6.6 0 0 1 .447.176.6.6 0 0 1 .175.447q0 .263-.175.432a.6.6 0 0 1-.447.168z"/></svg>"##);
svg_static!(DRAFT_RING, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 30 30"><rect x=".5" y=".5" width="29" height="29" rx="7.5" fill="none" stroke="#000" stroke-dasharray="3 2"/></svg>"##);
svg_static!(DASHED_RING, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><rect x="1" y="1" width="30" height="30" rx="7" fill="none" stroke="#000" stroke-width="2" stroke-dasharray="6 3" stroke-dashoffset="8.5"/></svg>"##);

/// Desktop's `CloseSmall` system icon.
static CLOSE_SMALL: std::sync::LazyLock<svg::Handle> = std::sync::LazyLock::new(|| {
    svg::Handle::from_memory(&br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path fill="#000" d="M7.042 13.999 6 12.957l2.938-2.958L6 7.06 7.042 6.02 10 8.957l2.938-2.937 1.041 1.041L11.042 10l2.937 2.958-1.041 1.042L10 11.06z"/></svg>"##[..])
});

/// Desktop's `ChatErrorIcon`: the exclamation mark in a ring of a message that failed to send.
static ERRORED: std::sync::LazyLock<svg::Handle> = std::sync::LazyLock::new(|| {
    svg::Handle::from_memory(&br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><path fill="#000" d="M5.9962 9.41198C6.17045 9.41198 6.31771 9.35304 6.438 9.23518C6.55828 9.1173 6.61842 8.97124 6.61842 8.797C6.61842 8.62275 6.55949 8.47549 6.44162 8.3552C6.32375 8.23492 6.17769 8.17478 6.00345 8.17478C5.8292 8.17478 5.68193 8.23371 5.56165 8.35158C5.44137 8.46946 5.38123 8.61551 5.38123 8.78975C5.38123 8.964 5.44016 9.11127 5.55802 9.23155C5.6759 9.35183 5.82196 9.41198 5.9962 9.41198ZM5.38123 6.93758H6.61842V2.49709H5.38123V6.93758Z"/><circle cx="6" cy="6" r="5.375" stroke="#000" fill="none" stroke-width="1.25"/></svg>"##[..])
});

/// Desktop's `MessageSentIcon` and `MessageReadIcon`.
static SENT: std::sync::LazyLock<[svg::Handle; 2]> = std::sync::LazyLock::new(|| {
    [path_svg("0 0 12 12", "M8.92188 4.54688L5.20312 8.25L3.07812 6.14062L3.875 5.34375L5.20312 6.65625L8.125 3.75L8.92188 4.54688ZM5.30839 1.24068C4.48466 1.36271 3.73212 1.67797 3.10161 2.15593L2.51178 0.99661C3.21347 0.498305 4.02703 0.152542 4.91178 0L5.30839 1.24068ZM2.14568 3.12203C1.66771 3.75254 1.34229 4.50508 1.23042 5.32881L-0.0102539 4.9322C0.152458 4.05763 0.498221 3.24407 0.986356 2.5322L2.14568 3.12203ZM7.06771 0.0101697L6.6711 1.25085C7.49483 1.36271 8.24737 1.68814 8.87788 2.1661L9.46771 1.00678C8.75585 0.518644 7.94229 0.172882 7.06771 0.0101697ZM1.22025 6.69153C1.34229 7.51525 1.65754 8.2678 2.13551 8.8983H2.14568L0.986356 9.48814C0.488051 8.78644 0.142288 7.97288 -0.0102539 7.08814L1.22025 6.69153ZM9.84398 3.12203C10.3219 3.75254 10.6372 4.50508 10.7592 5.32881L11.9999 4.9322C11.8474 4.04746 11.5016 3.2339 11.0033 2.5322L9.84398 3.12203ZM9.83381 8.8983C10.3118 8.2678 10.6372 7.51525 10.7491 6.69153L11.9897 7.08814C11.827 7.96271 11.4813 8.77627 10.9931 9.48814L9.83381 8.8983ZM5.30839 10.7695C4.48466 10.6576 3.73212 10.3322 3.10161 9.85424L2.51178 11.0136C3.22364 11.5017 4.0372 11.8475 4.91178 12.0102L5.30839 10.7695ZM6.6711 10.7797C7.49483 10.6576 8.24737 10.3424 8.87788 9.86441L9.46771 11.0237C8.76602 11.522 7.95246 11.8678 7.06771 12.0203L6.6711 10.7797Z"), path_svg("0 0 12 12", "M5.20312 8.25L8.92188 4.54688L8.125 3.75L5.20312 6.65625L3.875 5.34375L3.07813 6.14062L5.20312 8.25ZM6 12C5.17708 12 4.40104 11.8438 3.67188 11.5312C2.94271 11.2188 2.30469 10.7891 1.75781 10.2422C1.21094 9.69531 0.78125 9.05729 0.46875 8.32812C0.15625 7.59896 0 6.82292 0 6C0 5.16667 0.15625 4.38802 0.46875 3.66406C0.78125 2.9401 1.21094 2.30469 1.75781 1.75781C2.30469 1.21094 2.94271 0.78125 3.67188 0.46875C4.40104 0.15625 5.17708 0 6 0C6.83333 0 7.61198 0.15625 8.33594 0.46875C9.0599 0.78125 9.69531 1.21094 10.2422 1.75781C10.7891 2.30469 11.2188 2.9401 11.5312 3.66406C11.8438 4.38802 12 5.16667 12 6C12 6.82292 11.8438 7.59896 11.5312 8.32812C11.2188 9.05729 10.7891 9.69531 10.2422 10.2422C9.69531 10.7891 9.0599 11.2188 8.33594 11.5312C7.61198 11.8438 6.83333 12 6 12ZM6 10.875C7.35417 10.875 8.50521 10.401 9.45312 9.45312C10.401 8.50521 10.875 7.35417 10.875 6C10.875 4.64583 10.401 3.49479 9.45312 2.54688C8.50521 1.59896 7.35417 1.125 6 1.125C4.64583 1.125 3.49479 1.59896 2.54688 2.54688C1.59896 3.49479 1.125 4.64583 1.125 6C1.125 7.35417 1.59896 8.50521 2.54688 9.45312C3.49479 10.401 4.64583 10.875 6 10.875Z")]
});

// Desktop's `DownloadIcon` of a contact card's download button.
svg_static!(DOWNLOAD_ICON, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill-rule="evenodd" d="M20 15.25a.75.75 0 01.743.648l.007.102v2.2a2.55 2.55 0 01-2.382 2.545l-.168.005H5.8a2.55 2.55 0 01-2.545-2.382L3.25 18.2V16a.75.75 0 011.493-.102L4.75 16v2.2c0 .541.41.987.936 1.044l.114.006h12.4c.541 0 .987-.41 1.044-.936l.006-.114V16a.75.75 0 01.75-.75zM12 3.8c.418 0 .757.339.757.757v8.772l3.25-3.25a.757.757 0 011.071 1.07l-4.543 4.544a.757.757 0 01-1.07 0L6.922 11.15a.757.757 0 011.07-1.071l3.25 3.25V4.557c0-.418.34-.757.758-.757z"/></svg>"##);
// Desktop's `add-outline` system icon of "Add to a Label".
svg_static!(ADD_OUTLINE, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path d="M16.232 4.44A8.28 8.28 0 0 0 10.335 2a8.28 8.28 0 0 0-5.897 2.44c-3.25 3.252-3.25 8.538 0 11.79a8.28 8.28 0 0 0 5.897 2.44 8.28 8.28 0 0 0 5.897-2.44 8.27 8.27 0 0 0 2.438-5.89 8.3 8.3 0 0 0-2.438-5.9m-1.177 10.623a6.67 6.67 0 0 1-4.72 1.95 6.67 6.67 0 0 1-4.72-1.95c-2.604-2.607-2.604-6.84 0-9.435a6.63 6.63 0 0 1 4.72-1.95c1.782 0 3.459.699 4.72 1.95a6.63 6.63 0 0 1 1.948 4.723c0 1.782-.698 3.45-1.948 4.712"/><path d="M13.669 9.506h-2.5V7.004a.836.836 0 0 0-.834-.834.836.836 0 0 0-.834.834v2.502h-2.5a.836.836 0 0 0-.834.834c0 .459.376.834.834.834h2.5v2.502c0 .46.376.834.834.834a.836.836 0 0 0 .833-.834v-2.502h2.501a.836.836 0 0 0 .833-.834.836.836 0 0 0-.833-.834"/></svg>"##);
// Desktop's `MessagePendingIcon`.
svg_static!(PENDING, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><circle cx="6" cy="6" r="5.375" fill="none" stroke="#000" stroke-width="1.25"/><circle cx="3.3" cy="6" r=".9"/><circle cx="6" cy="6" r=".9"/><circle cx="8.7" cy="6" r=".9"/></svg>"##);

// Desktop's `remove` system icon: a white disc under a gray one that the cross cuts out of.
svg_static!(REMOVE, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path fill="#fff" d="M20 10c0 5.523-4.477 10-10 10S0 15.523 0 10 4.477 0 10 0s10 4.477 10 10"/><path fill="gray" d="M5.7 14.3a.95.95 0 0 0 .7.275.95.95 0 0 0 .7-.275l2.9-2.9 2.925 2.925q.275.274.688.262a.98.98 0 0 0 .687-.287.95.95 0 0 0 .275-.7.95.95 0 0 0-.275-.7L11.4 10l2.925-2.925a.9.9 0 0 0 .262-.688.98.98 0 0 0-.287-.687.95.95 0 0 0-.7-.275.95.95 0 0 0-.7.275L10 8.6 7.075 5.675a.9.9 0 0 0-.687-.263.98.98 0 0 0-.688.288.95.95 0 0 0-.275.7q0 .425.275.7L8.6 10l-2.925 2.925a.9.9 0 0 0-.262.687.98.98 0 0 0 .287.688M10 20a9.7 9.7 0 0 1-3.9-.788 10.1 10.1 0 0 1-3.175-2.137Q1.575 15.725.788 13.9A9.7 9.7 0 0 1 0 10q0-2.074.788-3.9a10.1 10.1 0 0 1 2.137-3.175Q4.275 1.575 6.1.787A9.7 9.7 0 0 1 10 0q2.075 0 3.9.787a10.1 10.1 0 0 1 3.175 2.138q1.35 1.35 2.137 3.175A9.7 9.7 0 0 1 20 10a9.7 9.7 0 0 1-.788 3.9 10.1 10.1 0 0 1-2.137 3.175q-1.35 1.35-3.175 2.137A9.7 9.7 0 0 1 10 20"/></svg>"##);
// Desktop's `OutlineCheck` of the composer's Edit Message button.
svg_static!(OUTLINE_CHECK, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path d="M17 5l-9.625 9.625L3 10.25" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/></svg>"##);
svg_static!(SEND_ARROW, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path transform="rotate(90 10 10)" d="m6.52 10.833 4.668 4.667L10 16.666 3.333 10 10 3.333 11.188 4.5 6.52 9.166h10.146v1.667z"/></svg>"##);
svg_static!(EYES, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 46 46" fill="#fff"><path d="M22.1197 25.5092C23.0085 30.1093 20.937 33.1 16.2324 34.009C11.5277 34.918 8.49126 32.9143 7.60244 28.3142L6.68822 23.5827C5.7994 18.9826 7.87085 15.9919 12.5755 15.0829C17.2802 14.1738 20.3166 16.1776 21.2054 20.7777L22.1197 25.5092ZM14.8746 30.5902C15.1743 32.1411 16.6446 33.1113 18.2307 32.8049C19.8168 32.4984 20.8199 31.0503 20.5202 29.4994C20.2205 27.9485 18.7503 26.9783 17.1641 27.2847C15.578 27.5912 14.575 29.0393 14.8746 30.5902Z"/><path d="M39.1455 22.1235C40.0344 26.7236 37.9629 29.7142 33.2583 30.6233C28.5536 31.5323 25.5171 29.5286 24.6283 24.9284L23.7141 20.1969C22.8253 15.5968 24.8967 12.6061 29.6014 11.6971C34.306 10.7881 37.3425 12.7918 38.2313 17.3919L39.1455 22.1235ZM31.9005 27.2045C32.2002 28.7554 33.6704 29.7256 35.2566 29.4191C36.8427 29.1126 37.8457 27.6645 37.5461 26.1136C37.2464 24.5627 35.7761 23.5925 34.19 23.899C32.6039 24.2055 31.6008 25.6536 31.9005 27.2045Z"/></svg>"##);

svg_static!(TUNE, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path d="M9.167 17.5v-5h1.666v1.667H17.5v1.666h-6.667V17.5zM2.5 15.833v-1.666h5v1.666zM5.833 12.5v-1.667H2.5V9.167h3.333V7.5H7.5v5zm3.334-1.667V9.167H17.5v1.666zM12.5 7.5v-5h1.667v1.667H17.5v1.666h-3.333V7.5zm-10-1.667V4.167h8.333v1.666z"/></svg>"##);

svg_static!(PIN, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M21.436 7.586l-3.998-4.02c-.752-.756-2.063-.764-2.83-.006-.196.196-.35.436-.418.629-.653 1.362-1.354 2.215-2.254 2.727l-.217.105c-.968.485-2.285.979-4.719.979-.266 0-.521.052-.766.152-.484.202-.879.595-1.082 1.084-.199.484-.199 1.041 0 1.525.104.249.25.471.435.651l3.235 3.235-3.822 5.353 5.352-3.822 3.227 3.227c.186.189.406.339.656.441.247.103.503.154.766.154s.519-.052.765-.154c.498-.205.883-.592 1.08-1.078.103-.242.155-.507.155-.768 0-2.436.494-3.752.978-4.721.496-.992 1.369-1.748 2.754-2.414.271-.104.51-.256.711-.457.772-.782.768-2.051-.008-2.822zm-5.248 4.801c-.819 1.643-1.188 3.37-1.195 5.604l-7.993-7.991c2.139 0 3.814-.335 5.396-1.084l.235-.105c1.399-.699 2.468-1.893 3.388-3.834l3.924 4.051c-1.863.893-3.056 1.96-3.755 3.359z"/></svg>"##);

/// Desktop's `TabletIcon`, `DesktopIcon` and `MobileIcon`.
static DEVICE_ICONS: std::sync::LazyLock<[svg::Handle; 3]> = std::sync::LazyLock::new(|| {
    [
        ("0 0 14 19", "M0.0605469 16.6621V2.35156C0.0605469 1.69303 0.270833 1.16178 0.691406 0.757812C1.11751 0.353841 1.67367 0.151855 2.35986 0.151855H11.6318C12.318 0.151855 12.8714 0.353841 13.292 0.757812C13.7181 1.16178 13.9312 1.69303 13.9312 2.35156V16.6621C13.9312 17.3151 13.7181 17.8436 13.292 18.2476C12.8714 18.6515 12.318 18.8535 11.6318 18.8535H2.35986C1.67367 18.8535 1.11751 18.6515 0.691406 18.2476C0.270833 17.8436 0.0605469 17.3151 0.0605469 16.6621ZM1.39697 16.438C1.39697 16.7756 1.49658 17.0384 1.6958 17.2266C1.89502 17.4202 2.17171 17.5171 2.52588 17.5171H11.4658C11.82 17.5171 12.0967 17.4202 12.2959 17.2266C12.4951 17.0384 12.5947 16.7756 12.5947 16.438V2.57568C12.5947 2.23258 12.4951 1.96696 12.2959 1.77881C12.0967 1.58512 11.82 1.48828 11.4658 1.48828H2.52588C2.17171 1.48828 1.89502 1.58512 1.6958 1.77881C1.49658 1.96696 1.39697 2.23258 1.39697 2.57568V16.438ZM4.64258 16.8862C4.5319 16.8862 4.44059 16.8503 4.36865 16.7783C4.29671 16.7064 4.26074 16.6123 4.26074 16.4961C4.26074 16.3799 4.29671 16.2858 4.36865 16.2139C4.44059 16.1475 4.5319 16.1143 4.64258 16.1143H9.34912C9.46533 16.1143 9.55941 16.1475 9.63135 16.2139C9.70329 16.2858 9.73926 16.3799 9.73926 16.4961C9.73926 16.6123 9.70329 16.7064 9.63135 16.7783C9.55941 16.8503 9.46533 16.8862 9.34912 16.8862H4.64258Z"),
        ("0 0 17 10", "M0.570801 8.96777C0.570801 8.76725 0.642415 8.59538 0.785645 8.45215C0.932454 8.30534 1.10612 8.23193 1.30664 8.23193H2.41309V1.92627C2.41309 1.47868 2.53662 1.13672 2.78369 0.900391C3.03434 0.664062 3.3763 0.545898 3.80957 0.545898H13.3916C13.8392 0.545898 14.1829 0.664062 14.4229 0.900391C14.6628 1.13672 14.7827 1.47868 14.7827 1.92627V8.23193H15.8892C16.0933 8.23193 16.2669 8.30534 16.4102 8.45215C16.557 8.59538 16.6304 8.76725 16.6304 8.96777C16.6304 9.17188 16.557 9.34554 16.4102 9.48877C16.2669 9.63558 16.0933 9.70898 15.8892 9.70898H1.30664C1.10612 9.70898 0.932454 9.63558 0.785645 9.48877C0.642415 9.34554 0.570801 9.17188 0.570801 8.96777ZM3.61084 8.23193H13.5903V2.22705C13.5903 2.06234 13.5492 1.94059 13.4668 1.86182C13.3844 1.77946 13.2627 1.73828 13.1016 1.73828H4.09961C3.93848 1.73828 3.81673 1.77946 3.73438 1.86182C3.65202 1.94059 3.61084 2.06234 3.61084 2.22705V8.23193Z"),
        ("0 0 12 19", "M2.92041 18.2891C2.24528 18.2891 1.7002 18.0898 1.28516 17.6914C0.870117 17.2985 0.662598 16.7783 0.662598 16.1309V2.87451C0.662598 2.22705 0.870117 1.70687 1.28516 1.31396C1.7002 0.915527 2.24528 0.716309 2.92041 0.716309H9.07129C9.75195 0.716309 10.297 0.915527 10.7065 1.31396C11.1216 1.70687 11.3291 2.22705 11.3291 2.87451V16.1309C11.3291 16.7783 11.1216 17.2985 10.7065 17.6914C10.297 18.0898 9.75195 18.2891 9.07129 18.2891H2.92041ZM3.09473 16.9526H8.90527C9.25391 16.9526 9.5223 16.8613 9.71045 16.6787C9.8986 16.5016 9.99268 16.2471 9.99268 15.915V3.09033C9.99268 2.7583 9.8986 2.50374 9.71045 2.32666C9.5223 2.14404 9.25391 2.05273 8.90527 2.05273H3.09473C2.74056 2.05273 2.4694 2.14404 2.28125 2.32666C2.0931 2.50374 1.99902 2.7583 1.99902 3.09033V15.915C1.99902 16.2471 2.0931 16.5016 2.28125 16.6787C2.4694 16.8613 2.74056 16.9526 3.09473 16.9526ZM4.24023 16.3467C4.12956 16.3467 4.03548 16.3107 3.95801 16.2388C3.88607 16.1668 3.8501 16.0728 3.8501 15.9565C3.8501 15.8403 3.88607 15.7463 3.95801 15.6743C4.03548 15.6079 4.12956 15.5747 4.24023 15.5747H7.76807C7.87874 15.5747 7.97005 15.6079 8.04199 15.6743C8.11393 15.7463 8.1499 15.8403 8.1499 15.9565C8.1499 16.0728 8.11393 16.1668 8.04199 16.2388C7.97005 16.3107 7.87874 16.3467 7.76807 16.3467H4.24023ZM4.99561 3.8125C4.82959 3.8125 4.68848 3.75716 4.57227 3.64648C4.46159 3.53027 4.40625 3.38916 4.40625 3.22314C4.40625 3.06266 4.46159 2.92708 4.57227 2.81641C4.68848 2.7002 4.82959 2.64209 4.99561 2.64209H7.00439C7.16488 2.64209 7.30046 2.7002 7.41113 2.81641C7.52734 2.92708 7.58545 3.06266 7.58545 3.22314C7.58545 3.38916 7.52734 3.53027 7.41113 3.64648C7.30046 3.75716 7.16488 3.8125 7.00439 3.8125H4.99561Z"),
    ]
    .map(|(view, d)| path_svg(view, d))
});
// Desktop's system `qr-code` of "Get the app" and of the Viber login steps.
svg_static!(QR_CODE, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path d="M3.333 9.167V2.5H10v6.667zM5 7.5h3.333V4.167H5zm-1.667 10v-6.667H10V17.5zM5 15.833h3.333V12.5H5zm6.667-6.666V2.5h6.666v6.667zM13.333 7.5h3.334V4.167h-3.334zm3.334 10v-1.667h1.666V17.5zm-5-5v-1.667h1.666V12.5zm1.666 1.667V12.5H15v1.667zm-1.666 1.666v-1.666h1.666v1.666zm1.666 1.667v-1.667H15V17.5zM15 15.833v-1.666h1.667v1.666zm0-3.333v-1.667h1.667V12.5zm1.667 1.667V12.5h1.666v1.667z"/></svg>"##);
// Desktop's `UnmuteIcon` (`Ase`) after the title of a muted chat row or pin.
svg_static!(BELL_OFF, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><path d="M1.99922 9.5V8.5H2.99922V5C2.99922 4.725 3.03464 4.45417 3.10547 4.1875C3.1763 3.92083 3.28255 3.66667 3.42422 3.425L4.17422 4.175C4.11589 4.30833 4.07214 4.44375 4.04297 4.58125C4.0138 4.71875 3.99922 4.85833 3.99922 5V8.5H7.09922L0.699219 2.1L1.39922 1.4L10.5992 10.6L9.89922 11.3L8.07422 9.5H1.99922ZM8.99922 7.575L7.99922 6.575V5C7.99922 4.45 7.80339 3.97917 7.41172 3.5875C7.02005 3.19583 6.54922 3 5.99922 3C5.78255 3 5.57422 3.03333 5.37422 3.1C5.17422 3.16667 4.99089 3.26667 4.82422 3.4L4.09922 2.675C4.26589 2.54167 4.44505 2.425 4.63672 2.325C4.82839 2.225 5.03255 2.15 5.24922 2.1V1.75C5.24922 1.54167 5.32213 1.36458 5.46797 1.21875C5.6138 1.07292 5.79089 1 5.99922 1C6.20755 1 6.38464 1.07292 6.53047 1.21875C6.6763 1.36458 6.74922 1.54167 6.74922 1.75V2.1C7.41589 2.26667 7.95755 2.61875 8.37422 3.15625C8.79088 3.69375 8.99922 4.30833 8.99922 5V7.575ZM5.99922 11C5.72422 11 5.4888 10.9021 5.29297 10.7063C5.09714 10.5104 4.99922 10.275 4.99922 10H6.99922C6.99922 10.275 6.9013 10.5104 6.70547 10.7063C6.50963 10.9021 6.27422 11 5.99922 11Z"/></svg>"##);

static COMPOSER_ICONS: std::sync::LazyLock<[svg::Handle; 11]> = std::sync::LazyLock::new(|| {
    [
        &br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path fill="currentColor" d="M9.167 10.833h-5V9.166h5v-5h1.666v5h5v1.667h-5v5H9.167z"/></svg>"##[..],
        &br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path transform="rotate(45 10 10)" fill="currentColor" d="M9.167 10.833h-5V9.166h5v-5h1.666v5h5v1.667h-5v5H9.167z"/></svg>"##[..],
        &br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path fill="currentColor" d="M12.917 9.167q.52 0 .885-.365t.365-.885-.365-.885a1.2 1.2 0 0 0-.885-.365q-.522 0-.886.365a1.2 1.2 0 0 0-.364.885q0 .52.364.885t.886.365m-5.834 0q.522 0 .886-.365t.364-.885q0-.52-.364-.885a1.2 1.2 0 0 0-.886-.365q-.52 0-.885.365a1.2 1.2 0 0 0-.365.885q0 .52.365.885t.885.365M10 14.584q1.416 0 2.573-.802a4.57 4.57 0 0 0 1.677-2.115h-8.5a4.57 4.57 0 0 0 1.677 2.115q1.156.802 2.573.802m0 3.75a8.1 8.1 0 0 1-3.25-.657 8.4 8.4 0 0 1-2.646-1.78 8.4 8.4 0 0 1-1.781-2.647A8.1 8.1 0 0 1 1.667 10q0-1.729.656-3.25a8.4 8.4 0 0 1 1.781-2.646 8.4 8.4 0 0 1 2.646-1.78A8.1 8.1 0 0 1 10 1.666q1.73 0 3.25.656a8.4 8.4 0 0 1 2.646 1.781 8.4 8.4 0 0 1 1.781 2.646 8.1 8.1 0 0 1 .656 3.25 8.1 8.1 0 0 1-.656 3.25 8.4 8.4 0 0 1-1.781 2.646 8.4 8.4 0 0 1-2.646 1.781 8.1 8.1 0 0 1-3.25.657m0-1.667q2.792 0 4.73-1.938 1.936-1.937 1.937-4.729 0-2.79-1.938-4.729Q12.792 3.334 10 3.334T5.27 5.27t-1.937 4.73q0 2.79 1.938 4.729Q7.209 16.667 10 16.667"/></svg>"##[..],
        &br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path fill="currentColor" d="M10 11.667a2.4 2.4 0 0 1-1.77-.73 2.4 2.4 0 0 1-.73-1.77v-5q0-1.042.73-1.77a2.4 2.4 0 0 1 1.77-.73 2.4 2.4 0 0 1 1.77.73q.73.728.73 1.77v5a2.4 2.4 0 0 1-.73 1.77 2.4 2.4 0 0 1-1.77.73M9.167 17.5v-2.562Q6.999 14.646 5.583 13T4.167 9.167h1.666q0 1.729 1.22 2.948Q8.27 13.333 10 13.334q1.729 0 2.948-1.22 1.218-1.218 1.219-2.947h1.666q0 2.187-1.416 3.833-1.418 1.646-3.584 1.938V17.5zM10 10q.354 0 .594-.24.24-.239.24-.593v-5a.8.8 0 0 0-.24-.594.8.8 0 0 0-.594-.24.8.8 0 0 0-.594.24.8.8 0 0 0-.24.594v5q0 .354.24.594T10 10"/></svg>"##[..],
        &br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path fill="currentColor" d="M4.167 17.5q-.688 0-1.177-.49a1.6 1.6 0 0 1-.49-1.177V4.167q0-.688.49-1.177.489-.49 1.177-.49h11.666q.688 0 1.177.49.49.489.49 1.177v11.666q0 .688-.49 1.177-.489.49-1.177.49zm0-1.667h11.666V4.167H4.167zm5-3.333h1.25v-5h-1.25zm-3.334 0H7.5q.354 0 .594-.24t.24-.593V10h-1.25v1.25H6.25v-2.5h2.083v-.417a.8.8 0 0 0-.24-.593.8.8 0 0 0-.593-.24H5.833a.8.8 0 0 0-.593.24.8.8 0 0 0-.24.593v3.334q0 .354.24.593.24.24.593.24m5.834 0h1.25v-1.667h1.666v-1.25h-1.666V8.75h2.5V7.5h-3.75z"/></svg>"##[..],
        &br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path fill="currentColor" d="M9.583 18.333q-1.915 0-3.25-1.333Q5 15.666 5 13.75V5q0-1.376.98-2.354a3.2 3.2 0 0 1 2.353-.98 3.2 3.2 0 0 1 2.355.98A3.2 3.2 0 0 1 11.667 5v7.916q0 .876-.604 1.48a2.01 2.01 0 0 1-1.48.604 2.01 2.01 0 0 1-1.479-.604 2.01 2.01 0 0 1-.604-1.48V5h1.25v7.916q0 .355.24.594.24.24.593.24.354 0 .594-.24t.24-.594V5q0-.875-.604-1.48a2.01 2.01 0 0 0-1.48-.603q-.875-.001-1.479.604A2.01 2.01 0 0 0 6.25 5v8.75q0 1.374.98 2.354a3.2 3.2 0 0 0 2.353.98 3.2 3.2 0 0 0 2.355-.98 3.2 3.2 0 0 0 .979-2.354V5h1.25v8.75q0 1.916-1.334 3.25-1.333 1.333-3.25 1.333"/></svg>"##[..],
        &br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path fill="currentColor" d="M4.697 15.303A7.5 7.5 0 0 0 17.5 9.993l-1.667.066a5.833 5.833 0 1 1-1.708-4.184h-1.768v1.768h4.714V2.929h-1.768v1.768A7.5 7.5 0 0 0 4.697 15.303"/><path fill="currentColor" d="M10.884 5.833v5L7.55 12.917l-.834-1.25L9.217 10V5.833z"/></svg>"##[..],
        &br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path fill="currentColor" d="M14.167 14.5v-9H12.5v9zm-3.334 3.833V1.667H9.167v16.666zm6.667-6.666V8.333h-1.667v3.333zM7.5 13.5v-7H5.833v7zm-3.333-1.834V8.333H2.5v3.333z"/></svg>"##[..],
        &br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="currentColor" d="M4.214 8.874q.65 0 1.182.322.536.323.859.86t.322 1.187q0 .645-.322 1.182a2.5 2.5 0 0 1-.86.86 2.24 2.24 0 0 1-1.181.321q-.645 0-1.182-.322a2.5 2.5 0 0 1-.86-.86 2.26 2.26 0 0 1-.321-1.18q0-.646.316-1.182a2.5 2.5 0 0 1 .86-.86 2.24 2.24 0 0 1 1.187-.328m0 .902q-.398 0-.73.204-.334.199-.533.533a1.4 1.4 0 0 0-.198.73q0 .398.198.73.2.334.532.532.333.199.73.2.4-.002.731-.2.333-.2.532-.531.198-.333.199-.73 0-.4-.2-.731-.198-.333-.53-.533a1.37 1.37 0 0 0-.731-.204m9.432.962q.208 0 .354.15.15.146.15.355 0 .205-.15.355a.48.48 0 0 1-.354.144H8.3a.495.495 0 0 1-.499-.499q0-.21.144-.354.145-.15.355-.15zM4.214 2.66q.65 0 1.182.322.536.317.859.854t.322 1.187q0 .645-.322 1.182a2.5 2.5 0 0 1-.86.864 2.24 2.24 0 0 1-1.181.323q-.645 0-1.182-.323a2.5 2.5 0 0 1-.86-.864 2.26 2.26 0 0 1-.321-1.182q0-.65.316-1.187.322-.537.86-.854a2.27 2.27 0 0 1 1.187-.322m.924 1.197q-.156 0-.258.162l-.956 1.536-.414-.52a.4.4 0 0 0-.118-.103.27.27 0 0 0-.14-.033.27.27 0 0 0-.198.086.3.3 0 0 0-.086.215q0 .124.08.215l.601.726a.6.6 0 0 0 .124.112q.07.043.162.043a.33.33 0 0 0 .29-.161l1.143-1.778a.43.43 0 0 0 .07-.225.25.25 0 0 0-.091-.194.3.3 0 0 0-.21-.08m8.508.666q.209.001.354.146.15.146.15.354 0 .21-.15.36a.48.48 0 0 1-.354.15H8.3a.47.47 0 0 1-.355-.15.5.5 0 0 1-.144-.36q0-.21.144-.354a.48.48 0 0 1 .355-.146z"/></svg>"##[..],
        &br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path fill="currentColor" fill-rule="evenodd" clip-rule="evenodd" d="M10.417 2.084A8.333 8.333 0 0 0 9.129 18.65a1.62 1.62 0 0 0 1.39-.464l7.668-7.672c.348-.348.546-.857.463-1.39a8.335 8.335 0 0 0-8.233-7.041M3.75 10.417a6.667 6.667 0 0 1 12.852-2.493 8.333 8.333 0 0 0-8.678 8.678 6.67 6.67 0 0 1-4.174-6.185m5.852 6.33 7.142-7.145a6.667 6.667 0 0 0-7.142 7.146"/></svg>"##[..],
        // Desktop's `nudge` system icon.
        &br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path fill="currentColor" d="M7.5 3a1 1 0 1 1 2 0v.65a3.75 3.75 0 0 1 2.75 3.6v2.92l1 1.58v.5h-9.5v-.5l1-1.58V7.25a3.75 3.75 0 0 1 2.75-3.6zM6.25 13.75a2.25 2.25 0 0 0 4.5 0z"/><path fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.2" d="M14.5 8.5q.75-1.5 1.5 0t1.5 0 1.5 0"/></svg>"##[..],
    ]
    .map(svg::Handle::from_memory)
});

svg_static!(DRAG_HANDLE, br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 -960 960 960"><path fill="currentColor" d="M160-360v-80h640v80H160Zm0-160v-80h640v80H160Z"/></svg>"#);
svg_static!(DELETE, br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 -960 960 960"><path fill="currentColor" d="M280-120q-33 0-56.5-23.5T200-200v-520h-40v-80h200v-40h240v40h200v80h-40v520q0 33-23.5 56.5T680-120H280Zm400-600H280v520h400v-520ZM360-280h80v-360h-80v360Zm160 0h80v-360h-80v360ZM280-720v520-520Z"/></svg>"#);
svg_static!(CHEVRON_RIGHT, br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path fill="currentColor" d="M10.5 10 6.667 6.167 7.833 5l5 5-5 5-1.166-1.167z"/></svg>"#);
svg_static!(
    POLL_ENDED,
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path fill="currentColor" d="M4 16V4h12v12z"/></svg>"#
);
svg_static!(POLL_CHECK, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="none" stroke="#000" stroke-width="1.5" d="M4.64 7.83 6.94 10.13 11.36 5.71"/></svg>"##);
// Desktop's `SearchIcon` of the search rows of Edit Spaces and Merge Chats.
svg_static!(SEARCH_ICON, br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M14.3333 15.5L9.08333 10.25C8.66667 10.5833 8.1875 10.8472 7.64583 11.0417C7.10417 11.2361 6.52778 11.3333 5.91667 11.3333C4.40278 11.3333 3.12153 10.809 2.07292 9.76042C1.02431 8.71181 0.5 7.43056 0.5 5.91667C0.5 4.40278 1.02431 3.12153 2.07292 2.07292C3.12153 1.02431 4.40278 0.5 5.91667 0.5C7.43056 0.5 8.71181 1.02431 9.76042 2.07292C10.809 3.12153 11.3333 4.40278 11.3333 5.91667C11.3333 6.52778 11.2361 7.10417 11.0417 7.64583C10.8472 8.1875 10.5833 8.66667 10.25 9.08333L15.5 14.3333L14.3333 15.5ZM5.91667 9.66667C6.95833 9.66667 7.84375 9.30208 8.57292 8.57292C9.30208 7.84375 9.66667 6.95833 9.66667 5.91667C9.66667 4.875 9.30208 3.98958 8.57292 3.26042C7.84375 2.53125 6.95833 2.16667 5.91667 2.16667C4.875 2.16667 3.98958 2.53125 3.26042 3.26042C2.53125 3.98958 2.16667 4.875 2.16667 5.91667C2.16667 6.95833 2.53125 7.84375 3.26042 8.57292C3.98958 9.30208 4.875 9.66667 5.91667 9.66667Z"/></svg>"#);
svg_static!(CHEVRON_DOWN, br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path fill="currentColor" d="m10 10.5 3.833-3.833L15 7.834l-5 5-5-5 1.167-1.167z"/></svg>"#);
svg_static!(TRASH, br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 448 512"><path fill="currentColor" d="M432 32H312l-9.4-18.7A24 24 0 0 0 281.1 0H166.8a23.72 23.72 0 0 0-21.4 13.3L136 32H16A16 16 0 0 0 0 48v32a16 16 0 0 0 16 16h416a16 16 0 0 0 16-16V48a16 16 0 0 0-16-16zM53.2 467a48 48 0 0 0 47.9 45h245.8a48 48 0 0 0 47.9-45L416 128H32z"/></svg>"#);

/// An icon of one path, in the box `view`.
pub(crate) fn path_svg(view: &str, d: &str) -> svg::Handle {
    let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{view}"><path d="{d}"/></svg>"#);
    svg::Handle::from_memory(svg.into_bytes())
}

/// An icon of one path in `currentColor`, in the box `view`.
fn path_icon(view: &str, d: &str) -> svg::Handle {
    let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{view}"><path fill="currentColor" d="{d}"/></svg>"#);
    svg::Handle::from_memory(svg.into_bytes())
}

/// Chat row hover actions: archive, unarchive, mark read, mark unread, context menu and delete draft.
static ROW_ACTIONS: std::sync::LazyLock<[svg::Handle; 7]> = std::sync::LazyLock::new(|| {
    [
        ("0 0 14 14", "M1.55556 14C1.12778 14 0.761444 13.8478 0.456555 13.5434C0.152185 13.2386 0 12.8722 0 12.4444V2.72222C0 2.52778 0.0324074 2.35278 0.0972222 2.19722C0.162037 2.04167 0.246296 1.89259 0.35 1.75L1.43889 0.427778C1.54259 0.285185 1.67222 0.178111 1.82778 0.106556C1.98333 0.0355186 2.15185 0 2.33333 0H11.6667C11.8481 0 12.0167 0.0355186 12.1722 0.106556C12.3278 0.178111 12.4574 0.285185 12.5611 0.427778L13.65 1.75C13.7537 1.89259 13.838 2.04167 13.9028 2.19722C13.9676 2.35278 14 2.52778 14 2.72222V12.4444C14 12.8722 13.8478 13.2386 13.5434 13.5434C13.2386 13.8478 12.8722 14 12.4444 14H1.55556ZM1.86667 2.33333H12.1333L11.4722 1.55556H2.52778L1.86667 2.33333ZM1.55556 3.88889V12.4444H12.4444V3.88889H1.55556ZM7 11.6667L10.1111 8.55556L9.02222 7.46667L7.77778 8.71111V5.44444H6.22222V8.71111L4.97778 7.46667L3.88889 8.55556L7 11.6667Z"),
        ("0 0 14 14", "M1.55556 14C1.12778 14 0.761444 13.8478 0.456555 13.5434C0.152185 13.2386 0 12.8722 0 12.4444V2.72222C0 2.52778 0.0324074 2.35278 0.0972222 2.19722C0.162037 2.04167 0.246296 1.89259 0.35 1.75L1.43889 0.427778C1.54259 0.285185 1.67222 0.178111 1.82778 0.106556C1.98333 0.0355186 2.15185 0 2.33333 0H11.6667C11.8481 0 12.0167 0.0355186 12.1722 0.106556C12.3278 0.178111 12.4574 0.285185 12.5611 0.427778L13.65 1.75C13.7537 1.89259 13.838 2.04167 13.9028 2.19722C13.9676 2.35278 14 2.52778 14 2.72222V12.4444C14 12.8722 13.8478 13.2386 13.5434 13.5434C13.2386 13.8478 12.8722 14 12.4444 14H1.55556ZM1.86667 2.33333H12.1333L11.4722 1.55556H2.52778L1.86667 2.33333ZM1.55556 3.88889V12.4444H12.4444V3.88889H1.55556ZM7 5L3.88889 8.11111L4.97778 9.2L6.22222 7.95556V11.2222H7.77778V7.95556L9.02222 9.2L10.1111 8.11111L7 5Z"),
        ("0 0 20 20", "M14.48 16.792 12 14.333l1.063-1.062 1.416 1.416 3.167-3.187 1.062 1.063zM2 18V3.5q0-.604.448-1.052A1.44 1.44 0 0 1 3.5 2h13q.604 0 1.052.448Q18 2.897 18 3.5v6h-1.5v-6h-13v10.875l.875-.875H10.5V15H5z"),
        ("0 0 20 20", "M2.667 18.137V4.934q0-.605.43-1.036.431-.43 1.037-.431h7.408a3.7 3.7 0 0 0 0 1.467H4.134v9.627l.843-.825H15.87V7.795q.421-.092.788-.248t.679-.412v6.601q0 .605-.431 1.036-.432.43-1.036.431H5.6zm12.47-11.736q-.918 0-1.56-.642a2.12 2.12 0 0 1-.641-1.559q0-.915.642-1.558A2.12 2.12 0 0 1 15.136 2q.917 0 1.559.642t.642 1.559q0 .915-.642 1.558a2.12 2.12 0 0 1-1.559.642"),
        ("0 0 181 38", "M19 38c10.493 0 19-8.507 19-19S29.493 0 19 0 0 8.507 0 19s8.507 19 19 19M90.25 38c10.493 0 19-8.507 19-19s-8.507-19-19-19-19 8.507-19 19 8.507 19 19 19M161.5 38c10.493 0 19-8.507 19-19s-8.507-19-19-19-19 8.507-19 19 8.507 19 19 19"),
        ("0 0 20 20", "M7.042 13.999 6 12.957l2.938-2.958L6 7.06 7.042 6.02 10 8.957l2.938-2.937 1.041 1.041L11.042 10l2.937 2.958-1.041 1.042L10 11.06z"),
        ("0 0 20 20", "m5.333 15.834-1.166-1.167L8.833 10 4.167 5.334l1.166-1.167L10 8.834l4.667-4.667 1.166 1.167L11.167 10l4.666 4.667-1.166 1.167L10 11.167z"),
    ]
    .map(|(vb, d)| path_icon(vb, d))
});

/// Selection bar icons: archive, unarchive, mute, unmute, low priority, inbox, remind me and more.
static SELECTION_ICONS: std::sync::LazyLock<[svg::Handle; 8]> = std::sync::LazyLock::new(|| {
    [
        ("0 0 20 20", "M4.556 17a1.5 1.5 0 0 1-1.1-.457A1.5 1.5 0 0 1 3 15.444V5.722q0-.292.097-.525.098-.232.253-.447l1.089-1.322a1 1 0 0 1 .389-.321Q5.06 3 5.333 3h9.334q.272 0 .505.107a1 1 0 0 1 .39.32L16.65 4.75q.156.214.253.447t.097.525v9.722a1.5 1.5 0 0 1-.457 1.1 1.5 1.5 0 0 1-1.099.456zm.31-11.667h10.267l-.66-.777H5.527zm-.31 1.556v8.555h10.888V6.89zM10 14.667l3.111-3.111-1.089-1.09-1.244 1.245V8.444H9.222v3.267l-1.244-1.244-1.09 1.089z"),
        ("0 0 21 20", "m10.5 8.25-3 3 1.063 1.063 1.187-1.188v3.125h1.5v-3.125l1.188 1.188L13.5 11.25zM5 7v8.5h11V7zm0 10q-.618 0-1.06-.44a1.45 1.45 0 0 1-.44-1.06V5.625q0-.292.11-.562.108-.272.328-.5l1.124-1.125A1.44 1.44 0 0 1 6.126 3h8.75q.294 0 .564.104t.498.333l1.126 1.126q.218.228.328.5.11.27.109.562V15.5q0 .619-.44 1.06-.44.44-1.06.44zm.125-11.5h10.75l-1-1h-8.75z"),
        ("0 0 20 20", "M3.332 15.834v-1.667h1.667V8.334q0-.688.177-1.355t.531-1.27l1.25 1.25q-.146.333-.219.677t-.073.698v5.833h5.167L1.165 3.5l1.167-1.166 15.333 15.333-1.166 1.167-3.042-3zm11.667-3.209-1.667-1.666V8.334a3.2 3.2 0 0 0-.98-2.355A3.2 3.2 0 0 0 10 5q-.542 0-1.042.167a3 3 0 0 0-.917.5L6.832 4.459a5.5 5.5 0 0 1 .896-.584q.48-.249 1.02-.375v-.583q0-.52.365-.885.364-.365.886-.365.52 0 .885.365t.365.885V3.5a4.8 4.8 0 0 1 2.708 1.76 4.88 4.88 0 0 1 1.042 3.074zm-5 5.709q-.688 0-1.177-.49a1.6 1.6 0 0 1-.49-1.177h3.333q0 .687-.49 1.177-.489.49-1.176.49"),
        ("0 0 20 20", "M3.333 15.834v-1.667H5V8.334A4.88 4.88 0 0 1 6.042 5.26 4.8 4.8 0 0 1 8.75 3.5v-.584q0-.52.365-.885.364-.365.885-.365.52 0 .885.365.366.365.365.885V3.5a4.8 4.8 0 0 1 2.708 1.76A4.88 4.88 0 0 1 15 8.335v5.833h1.667v1.667zm6.667 2.5q-.687 0-1.177-.49a1.6 1.6 0 0 1-.49-1.177h3.334q0 .687-.49 1.177t-1.177.49m-3.333-4.167h6.666V8.334a3.2 3.2 0 0 0-.979-2.355A3.2 3.2 0 0 0 10 5a3.2 3.2 0 0 0-2.354.98 3.2 3.2 0 0 0-.98 2.354z"),
        ("0 0 20 20", "M11.667 4.167h6.666v1.556h-6.666zm0 4.278h6.666V10h-6.666zm0 4.278h6.666v1.555h-6.666zm-10-3.5c0 2.784 2.433 5.055 5.416 5.055H7.5v1.556L10 13.5l-2.5-2.333v1.556h-.417c-2.066 0-3.75-1.572-3.75-3.5 0-1.93 1.684-3.5 3.75-3.5H10V4.167H7.083c-2.983 0-5.416 2.271-5.416 5.056"),
        ("0 0 20 20", "M15.833 2.5H4.158c-.925 0-1.65.742-1.65 1.667L2.5 15.833A1.66 1.66 0 0 0 4.158 17.5h11.675c.917 0 1.667-.75 1.667-1.667V4.167c0-.925-.75-1.667-1.667-1.667m0 10H12.5c0 1.383-1.125 2.5-2.5 2.5a2.5 2.5 0 0 1-2.5-2.5H4.158V4.167h11.675z"),
        ("0 0 20 20", "m12.75 13.917 1.167-1.167-3.084-3.083V5.834H9.167v4.5zM10 18.334a8.1 8.1 0 0 1-3.25-.657 8.4 8.4 0 0 1-2.646-1.78 8.4 8.4 0 0 1-1.781-2.647A8.1 8.1 0 0 1 1.667 10q0-1.729.656-3.25a8.4 8.4 0 0 1 1.781-2.646 8.4 8.4 0 0 1 2.646-1.78A8.1 8.1 0 0 1 10 1.666q1.73 0 3.25.656a8.4 8.4 0 0 1 2.646 1.781 8.4 8.4 0 0 1 1.781 2.646 8.1 8.1 0 0 1 .656 3.25 8.1 8.1 0 0 1-.656 3.25 8.4 8.4 0 0 1-1.781 2.646 8.4 8.4 0 0 1-2.646 1.781 8.1 8.1 0 0 1-3.25.657m0-1.667q2.77 0 4.719-1.948 1.947-1.947 1.948-4.719 0-2.77-1.948-4.718T10 3.334 5.281 5.282Q3.334 7.229 3.333 10t1.948 4.72T10 16.666"),
        ("0 0 20 20", "m10 10.5 3.833-3.833L15 7.834l-5 5-5-5 1.167-1.167z"),
    ]
    .map(|(vb, d)| path_icon(vb, d))
});

svg_static!(DROP_ARROW, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="#000"><path d="M12.625 14.375 17 10l-4.375-4.375-1.062 1.063 2.562 2.562H4.5V7H3v3.75h11.125l-2.562 2.563z"/></svg>"##);

// Desktop's `thumbnail-bar` system icon of "Show Sidebar".
svg_static!(THUMBNAIL_BAR, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="#000"><path d="M3.5 16q-.62 0-1.06-.44A1.45 1.45 0 0 1 2 14.5V5.493q0-.62.44-1.056A1.45 1.45 0 0 1 3.5 4h13q.62 0 1.06.44.44.442.44 1.06v9.006q0 .62-.44 1.056A1.45 1.45 0 0 1 16.5 16zM8 14.5h8.5v-9H8zm-1.5 0v-9h-3v9z"/></svg>"##);
svg_static!(SYS_ARROW_BACK, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="#000"><path d="m6.52 10.833 4.668 4.667L10 16.666 3.333 10 10 3.333 11.188 4.5 6.52 9.166h10.146v1.667z"/></svg>"##);

svg_static!(SYS_ROTATE, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="#000"><path d="M10 18.25q-1.083 0-2.052-.302a6.9 6.9 0 0 1-1.802-.865L7.229 16a5.5 5.5 0 0 0 2.771.75q2.271 0 3.885-1.615Q15.5 13.521 15.5 11.25t-1.615-3.906-4.01-1.594l1.188 1.188L10 8 7 5l3-3 1.063 1.063L9.875 4.25q3-.063 5.063 2.01T17 11.25q0 1.458-.552 2.73a7.1 7.1 0 0 1-1.5 2.218 7.1 7.1 0 0 1-2.219 1.5A6.8 6.8 0 0 1 10 18.25m-5-2-5-5 5-5 5 5zm0-2.125 2.875-2.875L5 8.375 2.125 11.25z"/></svg>"##);

svg_static!(SYS_EMOJI, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="#000"><path d="M12.917 9.167q.52 0 .885-.365t.365-.885-.365-.885a1.2 1.2 0 0 0-.885-.365q-.522 0-.886.365a1.2 1.2 0 0 0-.364.885q0 .52.364.885t.886.365m-5.834 0q.522 0 .886-.365t.364-.885q0-.52-.364-.885a1.2 1.2 0 0 0-.886-.365q-.52 0-.885.365a1.2 1.2 0 0 0-.365.885q0 .52.365.885t.885.365M10 14.584q1.416 0 2.573-.802a4.57 4.57 0 0 0 1.677-2.115h-8.5a4.57 4.57 0 0 0 1.677 2.115q1.156.802 2.573.802m0 3.75a8.1 8.1 0 0 1-3.25-.657 8.4 8.4 0 0 1-2.646-1.78 8.4 8.4 0 0 1-1.781-2.647A8.1 8.1 0 0 1 1.667 10q0-1.729.656-3.25a8.4 8.4 0 0 1 1.781-2.646 8.4 8.4 0 0 1 2.646-1.78A8.1 8.1 0 0 1 10 1.666q1.73 0 3.25.656a8.4 8.4 0 0 1 2.646 1.781 8.4 8.4 0 0 1 1.781 2.646 8.1 8.1 0 0 1 .656 3.25 8.1 8.1 0 0 1-.656 3.25 8.4 8.4 0 0 1-1.781 2.646 8.4 8.4 0 0 1-2.646 1.781 8.1 8.1 0 0 1-3.25.657m0-1.667q2.792 0 4.73-1.938 1.936-1.937 1.937-4.729 0-2.79-1.938-4.729Q12.792 3.334 10 3.334T5.27 5.27t-1.937 4.73q0 2.79 1.938 4.729Q7.209 16.667 10 16.667"/></svg>"##);
svg_static!(SYS_REPLY, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="#000"><path d="M15.833 15.834V12.5a2.4 2.4 0 0 0-.729-1.77 2.4 2.4 0 0 0-1.77-.73H5.687l3 3L7.5 14.167l-5-5 5-5 1.188 1.167-3 3h7.645q1.73 0 2.948 1.218 1.22 1.22 1.219 2.948v3.334z"/></svg>"##);
svg_static!(SYS_DELETE, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="#000"><path d="M5.833 17.5q-.687 0-1.177-.49a1.6 1.6 0 0 1-.49-1.177V5h-.833V3.333H7.5V2.5h5v.833h4.167V5h-.834v10.833q0 .688-.49 1.177-.489.49-1.176.49zM14.167 5H5.833v10.833h8.334zM7.5 14.167h1.667v-7.5H7.5zm3.333 0H12.5v-7.5h-1.667z"/></svg>"##);
svg_static!(SYS_DOWNLOAD,br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="#000"><path d="M10 13.333 5.833 9.166 7 7.958l2.167 2.167V3.333h1.666v6.792L13 7.958l1.167 1.208zm-5 3.333q-.687 0-1.177-.49A1.6 1.6 0 0 1 3.333 15v-2.5H5V15h10v-2.5h1.667V15q0 .687-.49 1.177t-1.177.49z"/></svg>"##);

/// Desktop's system icons file-default, videocam, link, sms, tune, search and done.
static MEDIA_ICONS: std::sync::LazyLock<[svg::Handle; 7]> = std::sync::LazyLock::new(|| {
    [
        "M5 18.334q-.687 0-1.177-.49a1.6 1.6 0 0 1-.49-1.177V3.334q0-.688.49-1.177T5 1.667h6.667l5 5v10q0 .687-.49 1.177t-1.177.49zM10.833 7.5V3.334H5v13.333h10V7.5z",
        "M3.333 16.666q-.687 0-1.177-.49A1.6 1.6 0 0 1 1.666 15V5q0-.688.49-1.177t1.177-.49h10q.688 0 1.177.49Q15 4.312 15 5v3.75l3.333-3.334v9.167L15 11.25V15q0 .687-.49 1.177-.489.49-1.177.49zm0-1.666h10V5h-10z",
        "M12.357 13.536 10 15.893q-1.223 1.222-2.946 1.222t-2.947-1.222q-1.222-1.224-1.222-2.947T4.107 10l2.357-2.357 1.179 1.179-2.357 2.357a2.4 2.4 0 0 0-.737 1.767q0 1.032.737 1.768.736.737 1.768.737 1.03 0 1.767-.737l2.358-2.357zm-4.125-.59-1.178-1.178 4.714-4.714 1.178 1.178zm5.304-.589-1.179-1.178 2.357-2.357a2.4 2.4 0 0 0 .737-1.768 2.4 2.4 0 0 0-.737-1.768 2.4 2.4 0 0 0-1.768-.737q-1.03 0-1.767.737L8.82 7.643 7.643 6.464 10 4.107q1.223-1.222 2.946-1.222t2.947 1.222q1.222 1.224 1.222 2.947T15.893 10z",
        "M6.667 9.167q.354 0 .593-.24.24-.24.24-.593a.8.8 0 0 0-.24-.594.8.8 0 0 0-.593-.24.8.8 0 0 0-.594.24.8.8 0 0 0-.24.594q0 .354.24.593.24.24.594.24m3.333 0q.354 0 .594-.24t.24-.593a.8.8 0 0 0-.24-.594A.8.8 0 0 0 10 7.5a.8.8 0 0 0-.594.24.8.8 0 0 0-.24.594q0 .354.24.593.24.24.594.24m3.333 0q.354 0 .594-.24t.24-.593a.8.8 0 0 0-.24-.594.8.8 0 0 0-.594-.24.8.8 0 0 0-.593.24.8.8 0 0 0-.24.594q0 .354.24.593.24.24.593.24M1.667 18.334v-15q0-.688.49-1.177.489-.49 1.176-.49h13.334q.687 0 1.177.49.49.489.49 1.177v10q0 .687-.49 1.177t-1.177.49H5zm2.625-5h12.375v-10H3.333V14.27z",
        "M9.167 17.5v-5h1.666v1.667H17.5v1.666h-6.667V17.5zM2.5 15.833v-1.666h5v1.666zM5.833 12.5v-1.667H2.5V9.167h3.333V7.5H7.5v5zm3.334-1.667V9.167H17.5v1.666zM12.5 7.5v-5h1.667v1.667H17.5v1.666h-3.333V7.5zm-10-1.667V4.167h8.333v1.666z",
        "m16.333 17.5-5.25-5.25a5.08 5.08 0 0 1-3.167 1.083q-2.27 0-3.843-1.573T2.5 7.917t1.573-3.844T7.917 2.5t3.843 1.573 1.573 3.844a5.08 5.08 0 0 1-1.083 3.166l5.25 5.25zm-8.416-5.833q1.562 0 2.656-1.094t1.094-2.656-1.094-2.657Q9.478 4.167 7.917 4.167T5.26 5.26Q4.167 6.355 4.167 7.917t1.093 2.656 2.657 1.094",
        "m7.958 15-4.75-4.75 1.188-1.187 3.562 3.562 7.646-7.646 1.188 1.188z",
    ]
    .map(|d| path_icon("0 0 20 20", d))
});

// Desktop's `download` icon, the Material `download`.
svg_static!(MAT_DOWNLOAD, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 -960 960 960" fill="#000"><path d="M480-320 280-520l56-58 104 104v-326h80v326l104-104 56 58-200 200ZM240-160q-33 0-56.5-23.5T160-240v-120h80v120h480v-120h80v120q0 33-23.5 56.5T720-160H240Z"/></svg>"##);
svg_static!(MAT_FORWARD, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 -960 960 960" fill="#000"><path d="m640-280-57-56 184-184-184-184 57-56 240 240-240 240ZM80-200v-160q0-83 58.5-141.5T280-560h247L383-704l57-56 240 240-240 240-57-56 144-144H280q-50 0-85 35t-35 85v160H80Z"/></svg>"##);

svg_static!(ZOOM_LEVEL, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 22 15" fill="#000"><path d="M20.64 14.343C21.01 14.343 21.303 14.237 21.52 14.026C21.736 13.816 21.845 13.534 21.845 13.183C21.845 12.937 21.798 12.679 21.705 12.409L17.995 2.346C17.837 1.877 17.603 1.53 17.292 1.304C16.982 1.079 16.583 0.966 16.097 0.966C15.177 0.966 14.562 1.423 14.251 2.336L10.498 12.488C10.4122 12.7219 10.3675 12.9689 10.366 13.218C10.366 13.563 10.469 13.838 10.674 14.04C10.879 14.242 11.16 14.343 11.518 14.343C11.863 14.343 12.134 14.261 12.331 14.097C12.527 13.933 12.675 13.666 12.774 13.297L13.636 10.915H18.531L19.393 13.297C19.493 13.666 19.64 13.933 19.836 14.097C20.033 14.261 20.301 14.343 20.641 14.343H20.64ZM17.995 8.999H14.198L16.07 3.479H16.123L17.995 9V8.999ZM7.87 14.325C8.175 14.325 8.42 14.233 8.608 14.048C8.7018 13.9545 8.77527 13.8427 8.8238 13.7195C8.87232 13.5962 8.89486 13.4643 8.89 13.332C8.89 13.209 8.878 13.09 8.854 12.976C8.8266 12.8487 8.78846 12.7239 8.74 12.603L6.14 5.606C5.987 5.19 5.782 4.883 5.524 4.684C5.267 4.484 4.939 4.384 4.54 4.384C4.165 4.384 3.85 4.484 3.595 4.684C3.34 4.883 3.137 5.19 2.985 5.606L0.381 12.603C0.292023 12.8359 0.244637 13.0827 0.241 13.332C0.241 13.642 0.332 13.886 0.517 14.062C0.702 14.237 0.952 14.325 1.269 14.325C1.532 14.325 1.746 14.25 1.91 14.101C2.074 13.951 2.203 13.707 2.297 13.367L2.851 11.741H6.261L6.814 13.385C6.902 13.725 7.031 13.966 7.201 14.11C7.371 14.253 7.594 14.325 7.869 14.325H7.87ZM5.787 10.16H3.31L4.45 6.494H4.626L5.786 10.159L5.787 10.16Z"/></svg>"##);
svg_static!(MAT_SYNC, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 -960 960 960" fill="#000"><path d="M160-160v-80h110l-16-14q-52-46-73-105t-21-119q0-111 66.5-197.5T400-790v84q-72 26-116 88.5T240-478q0 45 17 87.5t53 78.5l10 10v-98h80v240H160Zm400-10v-84q72-26 116-88.5T720-482q0-45-17-87.5T650-648l-10-10v98h-80v-240h240v80H690l16 14q49 49 71.5 106.5T800-482q0 111-66.5 197.5T560-170Z"/></svg>"##);
svg_static!(MAT_EXPAND_LESS, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 -960 960 960" fill="#000"><path d="M480-528 296-344l-56-56 240-240 240 240-56 56-184-184Z"/></svg>"##);
svg_static!(MAT_LINK, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 -960 960 960" fill="#000"><path d="M440-280H280q-83 0-141.5-58.5T80-480q0-83 58.5-141.5T280-680h160v80H280q-50 0-85 35t-35 85q0 50 35 85t85 35h160v80ZM320-440v-80h320v80H320Zm200 160v-80h160q50 0 85-35t35-85q0-50-35-85t-85-35H520v-80h160q83 0 141.5 58.5T880-480q0 83-58.5 141.5T680-280H520Z"/></svg>"##);

/// Desktop's `oo` for a US number: "+1 415-555-0142".
fn fmt_phone(s: &str) -> String {
    let b = s.as_bytes();
    if b.len() == 12 && b.starts_with(b"+1") && b[2..].iter().all(u8::is_ascii_digit) {
        format!("+1 {}-{}-{}", &s[2..5], &s[5..8], &s[8..12])
    } else {
        s.to_string()
    }
}

/// The rail ID of Desktop's draft label, which shows while Create Label is open.
/// Desktop's `Jee` sidebar width of 320px, less the 68px space bar.
const SIDEBAR_WIDTH: f32 = 252.0;
/// Desktop's `wxe`: the number of actions that Undo remembers.
const UNDO_DEPTH: usize = 100;

/// Desktop's `Oct`: a typing notice ends 3 seconds after the last key.
const TYPING_STOP: Duration = Duration::from_secs(3);
const LABEL_DRAFT: &str = "label:draft";

fn ordered_spaces(mut all: Vec<String>, order: &[SpaceOrder]) -> Vec<String> {
    let at = |id: &str| order.iter().position(|o| o.id == id);
    all.retain(|id| at(id).is_none_or(|i| order[i].visible));
    all.sort_by_key(|id| at(id).unwrap_or(usize::MAX));
    all
}

/// The spaces that Edit Spaces hides, in the `spaces_order` order.
fn hidden_spaces(st: &BeeperStore) -> Vec<String> {
    let all = all_spaces(st);
    let hidden = st.settings.spaces_order.iter().filter(|o| !o.visible && all.contains(&o.id));
    hidden.map(|o| o.id.clone()).collect()
}

/// The `chat_menu` key of Desktop's space sheet (`zft`), which opens from the sidebar header title.
const SPACE_SHEET: &str = "space:sheet";
/// The `chat_menu` key of the "Switch Chat" hover card of the composer.
const SWITCH_CARD: &str = "switch:card";

/// The `chat_menu` key of Desktop's sidebar background menu (`Gct`).
const SIDEBAR_MENU: &str = "sidebar:menu";

/// The `chat_menu` key prefix of the Snooze menu (`Jde`) of the Chat Info toolbar, before the chat ID.
const SNOOZE_MENU: &str = "snooze:";

/// Desktop's `getLastParticipantName`: the first word of the current name of the sender of a chat preview, or the
/// whole name when it is the phone number.
fn sender_first_name(u: &User) -> String {
    let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
    let full = u.full_name.as_deref().map(str::trim).filter(|f| !f.is_empty());
    match (full, &u.phone_number) {
        (Some(f), Some(ph)) if !digits(ph).is_empty() && digits(f) == digits(ph) => f.into(),
        _ => member_name(u).split_whitespace().next().unwrap_or_default().into(),
    }
}

/// The link of a spoiler in a message: a click shows the spoilers of the message.
pub(crate) const SPOILER: &str = "beeper-spoiler:";
/// The link of a mention of another person in a message: the chat, a space and the user ID.
pub(crate) const MENTION: &str = "beeper-mention:";

/// Desktop's `messageSender`: the name of the sender's current member, or the name that came with the message.
fn sender_label(chat: &Chat, m: &Message) -> String {
    let member = chat.participants.items.iter().find(|u| u.id == m.sender_id);
    let fallback = || overlay(&m.sender_id).and_then(|o| o.name).or_else(|| m.sender_name.clone()).expect("sender name");
    member.map_or_else(fallback, member_name)
}

/// Desktop's `mD`: a participant has a name of its own, not only a phone number or an email.
fn real_name(u: &User) -> bool {
    let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
    let full = u.full_name.as_deref().filter(|f| !f.is_empty());
    u.custom_nickname.is_some()
        || u.username.is_some()
        || full.is_some_and(|f| !u.phone_number.as_deref().is_some_and(|ph| digits(ph) == digits(f)) && u.email.as_deref() != Some(f))
}

thread_local! {
    /// Desktop's `senderOverridesStore`, which [`BeeperGuiApp::view`] takes from the store before it draws.
    static OVERRIDES: std::cell::RefCell<beeper_core::store::SenderOverrides> = Default::default();
}

/// Desktop's `applyProfileOverlays`: the name and photo that another chat puts on the person `id`.
fn overlay(id: &str) -> Option<beeper_core::store::SenderProfile> {
    OVERRIDES.with(|o| o.borrow().get(id).cloned())
}

/// The photo of a person, with Desktop's overlay.
fn user_img(u: &User) -> Option<String> {
    overlay(&u.id).and_then(|o| o.img_url).or_else(|| u.img_url.clone())
}

/// Desktop's `Fr`: the name of a participant, with Desktop's overlay.
fn member_name(u: &User) -> String {
    if let Some(name) = overlay(&u.id).and_then(|o| o.name) {
        return name;
    }
    [&u.custom_nickname, &u.full_name, &u.username, &u.email]
        .into_iter()
        .find_map(Clone::clone)
        .or_else(|| u.phone_number.as_deref().map(fmt_phone))
        .unwrap_or_else(|| u.id.clone())
}

/// Desktop's `getAltAccountThreads`: the newest direct chat with the other member on each other account, by the
/// first of the username, phone number, email and user ID that finds any, newest first.
fn alt_chats<'s>(st: &'s BeeperStore, chat: &Chat, u: &User) -> Vec<&'s Chat> {
    let keys: [fn(&User) -> Option<&str>; 4] =
        [|u| u.username.as_deref(), |u| u.phone_number.as_deref(), |u| u.email.as_deref(), |u| Some(&u.id)];
    let other = |c: &'s Chat| c.participants.items.iter().find(|u| u.is_self != Some(true));
    let accounts = st.accounts.iter().map(|a| &a.account_id).filter(|a| **a != chat.account_id);
    let accounts: Vec<&String> = accounts.collect();
    keys.iter()
        .find_map(|key| {
            let want = key(u)?;
            let newest = |a: &&String| {
                let dms = st.chats.iter().filter(|c| c.account_id == **a && c.chat_type == "single");
                dms.filter(|c| other(c).and_then(key) == Some(want)).max_by(|x, y| x.last_activity.cmp(&y.last_activity))
            };
            let mut found: Vec<&Chat> = accounts.iter().filter_map(newest).collect();
            found.sort_by(|x, y| y.last_activity.cmp(&x.last_activity));
            (!found.is_empty()).then_some(found)
        })
        .unwrap_or_default()
}

/// A username with Desktop's leading `@`.
fn handle(u: &User) -> Option<String> {
    u.username.as_ref().map(|n| if n.starts_with('@') { n.clone() } else { format!("@{n}") })
}

/// Desktop's user card: its width, the part of its 88 px avatar inside the card, and its height with buttons.
const CARD_W: f32 = 200.0;
const CARD_FACE_IN: f32 = 88.0 / 3.0;
/// The height of a user card with only its avatar and name.
const CARD_H: f32 = 88.0 + 8.0 + 18.0 + 8.0;
/// The Chat Info context menus: the identity header, the title, a member, a bookmark, a contact detail and the
/// Manage menu of a merged chat.
const INFO_MENUS: [&str; 8] = ["info:", "copy:", "member:", "bookmark:", "contact:", "mention:", "vcard:", "merged:"];

/// Desktop's `setPersonalRoomName` gate: the feature is on or the chat has a personal name or photo, and the chat
/// is a Matrix room that is not merged (`canSetPersonalOverrides`, `personalOverridesApply`).
fn can_edit_for_me(st: &BeeperStore, c: &Chat) -> bool {
    let room = c.id.starts_with('!') && c.merge.is_none() && c.merged_into_chat_id.is_none();
    room && (st.feature("personal-room-overrides").on || c.personal.is_some())
}

/// Desktop's sidebar overflow menu (`Plt`): the hidden spaces, then New Label…, Edit Spaces… and Add/Remove Accounts…,
/// with `None` for a separator.
fn more_menu(st: &BeeperStore) -> Vec<Option<(String, UiMessage)>> {
    let unread = st.chats.iter().any(|c| st.new_request(c));
    let hidden = hidden_spaces(st);
    let mut items: Vec<_> = hidden
        .iter()
        .map(|id| {
            let name = space_name(st, id);
            let label = if id == "requests" && unread { format!("• {name}") } else { name };
            Some((label, space_msg(id)))
        })
        .collect();
    if !hidden.is_empty() {
        items.push(None);
    }
    if st.feature("labels-v2").show {
        items.extend([Some((tr("New Label…").into(), UiMessage::Labels(labels::Msg::OpenCreate(Vec::new())))), None]);
    }
    items.push(Some((tr("Edit Spaces…").into(), UiMessage::OpenEditSpaces)));
    items.push(Some((tr("Add/Remove Accounts…").into(), UiMessage::Settings(settings::Msg::Open(SettingsTab::Accounts)))));
    items
}

/// Desktop's `selectSpace` for a menu row of the space `id`. The Create Label space opens Create Label.
fn space_msg(id: &str) -> UiMessage {
    match RAIL_VIEWS.iter().find(|v| v.0 == id).map(|v| v.1) {
        Some(Some(tab)) => UiMessage::ChatList(chat_list::Msg::SelectTab(tab)),
        Some(None) => UiMessage::Labels(labels::Msg::OpenCreate(Vec::new())),
        None => UiMessage::Rail(rail::Msg::Select(Some(id.into()))),
    }
}

/// Desktop's `canAcceptRequest` and `canDeclineRequest` of a message request chat.
fn request_answers(c: &Chat) -> (bool, bool) {
    let request = c.is_request == Some(true);
    (request && c.can_accept_request, request && c.delete_modes & DELETE_FOR_ME != 0)
}

/// Desktop's `getSpaceName`.
fn space_name(st: &BeeperStore, id: &str) -> String {
    match id {
        "inbox" => tr("Inbox").into(),
        "archive" => trx("Archive", "archive space name").into(),
        "reminders" => tr("Reminders").into(),
        "snoozed" => trx("Snoozed", "space name for snoozed chats").into(),
        "requests" => tr("Requests").into(),
        "low_priority" => tr("Low Priority").into(),
        "scheduled" => tr("Send Later").into(),
        LABEL_NUDGE => tr("Create Label").into(),
        _ => {
            match (rail_label(st, id), network_space(st, id)) {
                (Some(l), _) if l.name.is_empty() => trx("Label", "fallback label space name").into(),
                (Some(l), _) => l.name.clone(),
                (None, Some(n)) => format!("{} ({})", n.name, account_display_name(st, &n.account_id, account_ids(st))),
                // Desktop's `accountDisplayName`: "<user> · <network>" when the bridge has more than one account.
                (None, None) => account_display_name(st, id, account_ids(st)),
            }
        }
    }
}

/// Desktop's `remoteStatusText`: the state of a bridge login that is not connected.
fn status_text(st: &BeeperStore, account_id: &str) -> Option<&'static str> {
    let a = st.bridge_accounts.iter().find(|a| a.account_id == account_id)?;
    match a.state.as_str() {
        "TRANSIENT_DISCONNECT" => Some("Connection Interrupted"),
        "UNKNOWN_ERROR" => Some("Disconnected"),
        "UNCONFIGURED" => Some("Connection Required"),
        "BAD_CREDENTIALS" => Some("Reconnect Required"),
        // Desktop's `remoteStatusText` for any other state with `remoteHasError`.
        _ => a.remote_error.is_some().then_some("Attention Required"),
    }
}

/// Desktop's `reauthenticate` of an account whose bridge asks for a new login (`computedRequiresReauth`): it opens
/// the Add Account window for the login. Rusty-Beeper logs in to the Beeper Cloud bridges only.
fn reconnect(st: &BeeperStore, account: &str) -> Option<UiMessage> {
    let b = st.bridge_accounts.iter().find(|b| b.account_id == account && b.state == "BAD_CREDENTIALS")?;
    let cloud = beeper_core::config::find_network(&b.bridge_id).and_then(beeper_core::config::cloud_bridge);
    let can = !st.config.demo && b.mode == BridgeMode::Cloud && cloud.is_some();
    can.then(|| UiMessage::OpenAddAccount(b.bridge_id.clone(), Some(b.login_id.clone())))
}

/// Desktop's `remoteHasError` of the account of an account or network space: the status that the space shows.
fn space_error(st: &BeeperStore, id: &str) -> Option<&'static str> {
    rail_label(st, id).is_none().then(|| status_text(st, &rail_owner(st, id))).flatten()
}

/// Desktop's `getSpaceSubtitle`: the chats, reminders, requests or scheduled messages of a space.
fn space_subtitle(st: &BeeperStore, id: &str) -> Option<String> {
    let count = |f: &dyn Fn(&Chat) -> bool| st.chats.iter().filter(|c| c.listed() && f(c)).count();
    let listed = |c: &Chat| c.flags & (CHAT_ARCHIVED | CHAT_LOW_PRIORITY) == 0;
    let chats = |n: usize| trn("%d Chat", "%d Chats", n, &[&n]);
    Some(match id {
        "inbox" => chats(count(&|c| c.flags & (CHAT_HIDDEN | CHAT_ARCHIVED | CHAT_LOW_PRIORITY | CHAT_REQUEST) == 0)),
        "archive" => chats(count(&|c| c.flags & CHAT_ARCHIVED != 0)),
        "reminders" => {
            let n = count(&|c| c.reminder.is_some() || !st.message_reminders_of(&c.id).is_empty());
            trn("%d Reminder", "%d Reminders", n, &[&n])
        }
        "snoozed" => chats(count(&|c| crate::reminders::snoozed_until(st, c).is_some() && c.flags & CHAT_HIDDEN == 0 && listed(c))),
        "requests" => {
            let n = count(&|c| c.flags & CHAT_REQUEST != 0 && c.flags & CHAT_HIDDEN == 0);
            trn("%d Request", "%d Requests", n, &[&n])
        }
        "low_priority" => {
            let n = count(&|c| c.flags & CHAT_LOW_PRIORITY != 0 && c.flags & CHAT_HIDDEN == 0);
            trn("%d Low Priority Chat", "%d Low Priority Chats", n, &[&n])
        }
        "scheduled" => trn("%d Message", "%d Messages", st.scheduled.len(), &[&st.scheduled.len()]),
        LABEL_NUDGE => return None,
        _ => chats(count(&|c| in_rail_entry(st, id, c) && listed(c))),
    })
}

/// The stored message `id`, which can be in a chat that is not loaded.
fn stored(st: &BeeperStore, id: &str) -> Message {
    st.stored_message(id).expect("a stored message")
}

/// Desktop's `rootMessageIDs`: the first message of the reply chain of `m`, which can be a message that is not loaded.
fn reply_root<'s>(st: &'s BeeperStore, m: &'s Message) -> &'s str {
    reply_root_with(st, m, |_, _| ())
}

/// [`reply_root`], which shows `look` each message ID that the chain looks up, and the message when it is loaded.
fn reply_root_with<'s>(st: &'s BeeperStore, mut m: &'s Message, mut look: impl FnMut(&'s str, Option<&'s Message>)) -> &'s str {
    let mut seen = HashSet::new();
    while m.thread_root.is_none() {
        let Some(r) = m.linked_message_id.as_deref().filter(|r| *r != m.id && seen.insert(&m.id)) else { return &m.id };
        let next = st.loaded(r);
        look(r, next);
        match next {
            Some(next) => m = next,
            None => return r,
        }
    }
    m.thread_root.as_deref().expect("the loop ends at a thread reply")
}

/// Desktop's `canBroadcastOutsideThread`: threads in a Slack (Desktop's `slackgo`) or a Beeper chat.
fn can_broadcast(st: &BeeperStore, chat: &Chat) -> bool {
    st.threaded(chat) && matches!(account_network(&chat.account_id).bridge_type, "slack" | "hungryserv")
}

fn network_label(account_id: &str) -> &'static str {
    match brand_key(account_id) {
        "beeper" => "Beeper",
        _ => account_network(account_id).display_name,
    }
}

fn chat_network(c: &Chat) -> String {
    let plat = if c.merge.is_some() { merged::chat_platform(c) } else { network_label(&c.account_id) };
    c.network_name.as_deref().map_or_else(|| plat.to_string(), |n| format!("{n} • {plat}"))
}

/// The title of a chat in the search results: its name, then its handle or network in the secondary color.
fn chat_search_title<'a>(p: &Palette, c: &Chat) -> iced::widget::Row<'a, UiMessage> {
    row![
        ell(&c.title, 260.0, 13.0, Weight::Semibold).color(p.strong),
        ell(&chat_search_subtitle(c), 220.0, 13.0, Weight::Normal).color(p.sub),
    ]
    .spacing(4)
    .align_y(Center)
}

fn chat_search_subtitle(c: &Chat) -> String {
    let net = chat_network(c);
    if let Some(u) = (c.chat_type == "single").then(|| c.participants.items.iter().find(|u| u.is_self != Some(true))).flatten() {
        let sub = u
            .username
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|s| format!("@{}", s.trim_start_matches('@')))
            .or_else(|| u.phone_number.as_deref().filter(|s| !s.is_empty()).map(fmt_phone))
            .or_else(|| u.email.clone().filter(|s| !s.is_empty()));
        if let Some(sub) = sub.filter(|s| s != &c.title) {
            return sub;
        }
    }
    net
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SearchFilters {
    pub accounts: Vec<String>,
    pub sent: Option<bool>,
    pub group: Option<bool>,
    pub period: Option<usize>,
    pub media: Vec<usize>,
}

impl SearchFilters {
    /// The filters that are set, like the keys of Desktop's `searchFilters`.
    pub fn count(&self) -> usize {
        let set = [self.accounts.is_empty(), self.sent.is_none(), self.group.is_none(), self.period.is_none()];
        set.into_iter().chain([self.media.is_empty()]).filter(|&empty| !empty).count()
    }
}

#[derive(Debug, Clone)]
pub enum SearchPick {
    Account(String),
    Sent(bool),
    Group(bool),
    Period(usize),
    Media(usize),
}

const SEARCH_CHIPS: [&str; 4] = ["Accounts", "Message type", "Time period", "Media"];
const MEDIA_KINDS: [&str; 5] = ["Images", "Videos", "Audio", "Links", "Files"];
const PERIODS: [&str; 6] = ["Last hour", "Today", "Yesterday", "This week", "Last 30 days", "The last year"];

impl SearchFilters {
    fn label(&self, chip: usize) -> Option<String> {
        match chip {
            0 => match self.accounts.as_slice() {
                [] => None,
                [a] => Some(network_label(a).to_string()),
                many => Some(trn("%d Account", "%d Accounts", many.len(), &[&many.len()])),
            },
            1 => {
                let label = match (self.sent, self.group) {
                    (None, None) => return None,
                    (Some(true), None) => "Sent messages",
                    (Some(false), None) => "Received messages",
                    (None, Some(true)) => "Group messages",
                    (None, Some(false)) => "Direct messages",
                    (Some(true), Some(true)) => "Sent group messages",
                    (Some(true), Some(false)) => "Sent direct messages",
                    (Some(false), Some(true)) => "Received group messages",
                    (Some(false), Some(false)) => "Received direct messages",
                };
                Some(tr(label).into())
            }
            2 => self.period.map(|i| tr(PERIODS[i]).to_string()),
            _ => (!self.media.is_empty()).then(|| self.media.iter().map(|&k| tr(MEDIA_KINDS[k])).collect::<Vec<_>>().join(", ")),
        }
    }

    /// Desktop's `UY` without the text: the search operators of the filters and of the searched chat `room`.
    fn operators(&self, room: Option<&str>) -> String {
        let mut ops: Vec<String> = match self.media.len() {
            5 => vec!["has:attachment".into()],
            _ => (0..5).filter(|k| self.media.contains(k)).map(|k| format!("has:{}", search::HAS[k].0)).collect(),
        };
        ops.extend(self.sent.map(|me| if me { "from:me" } else { "from:others" }.to_string()));
        ops.extend(self.group.map(|g| if g { "in:group" } else { "in:dm" }.to_string()));
        ops.extend(room.map(|r| format!("in:{r}")));
        ops.extend(self.accounts.iter().map(|a| format!("network:{a}")));
        match self.period.map(|i| search::DATES[i]) {
            Some("yesterday") => ops.extend(["before:today".into(), "after:yesterday".into()]),
            Some(key) => ops.push(format!("after:{key}")),
            None => {}
        }
        ops.join(" ")
    }
}

/// Finds the bounds on the screen of the container with the given id: its layout bounds less the scroll of the
/// scrollables around it.
struct Find {
    id: iced::widget::Id,
    found: Option<iced::Rectangle>,
    /// The scroll of the scrollables around the widget, and of the scrollable whose content comes next.
    scrolled: Vector,
    next: Vector,
}

impl Find {
    fn new(id: impl Into<iced::widget::Id>) -> Self {
        Self { id: id.into(), found: None, scrolled: Vector::ZERO, next: Vector::ZERO }
    }
}

impl iced::advanced::widget::Operation<iced::Rectangle> for Find {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation<iced::Rectangle>)) {
        let outer = self.scrolled;
        self.scrolled = outer + std::mem::take(&mut self.next);
        operate(self);
        self.scrolled = outer;
    }

    fn scrollable(
        &mut self, _: Option<&iced::widget::Id>, _: iced::Rectangle, _: iced::Rectangle, translation: Vector,
        _: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        self.next = translation;
    }

    fn container(&mut self, id: Option<&iced::widget::Id>, bounds: iced::Rectangle) {
        if id == Some(&self.id) {
            self.found = Some(iced::Rectangle { x: bounds.x - self.scrolled.x, y: bounds.y - self.scrolled.y, ..bounds });
        }
    }

    fn finish(&self) -> iced::advanced::widget::operation::Outcome<iced::Rectangle> {
        iced::advanced::widget::operation::Outcome::Some(self.found.expect("the container is shown"))
    }
}

/// The `width` and `height` attributes of an SVG document.
fn svg_size(doc: &[u8]) -> (f32, f32) {
    let doc = std::str::from_utf8(doc).expect("UTF-8 SVG");
    let attr = |name: &str| -> f32 {
        let at = doc.find(&format!(" {name}=\"")).unwrap_or_else(|| panic!("the SVG has a {name}")) + name.len() + 3;
        doc[at..].split('"').next().and_then(|v| v.parse().ok()).unwrap_or_else(|| panic!("the SVG {name} is a number"))
    };
    (attr("width"), attr("height"))
}

fn ease_out(x: f32) -> f32 {
    1.0 - (1.0 - x) * (1.0 - x)
}

/// CSS `cubic-bezier(.22, 1, .36, 1)`.
fn ease_out_quint(x: f32) -> f32 {
    cubic_bezier(x, [0.22, 1.0, 0.36, 1.0])
}

/// Desktop's `IJ`: when a pending message shows "Still sending...", 5 s after it, or 12 s with attachments.
fn still_sending_at(m: &Message) -> i64 {
    let wait = if m.attachments.is_empty() { 5_000 } else { 12_000 };
    millis_from_rfc3339(&m.timestamp).expect("RFC 3339 timestamp") + wait
}

/// Desktop's `animate-on-insert` for your pending message, with "Enable message animations" on: the eased
/// progress of its 260 ms `message-send-insert` animation.
fn send_rise(st: &BeeperStore, m: &Message) -> Option<f32> {
    let age = now_unix_millis() - millis_from_rfc3339(&m.timestamp).expect("RFC 3339 timestamp");
    let pending = m.is_sender == Some(true) && m.id.starts_with("msg_");
    (pending && age < 260 && st.settings.on("messageAnimations")).then(|| ease_out_quint(age.max(0) as f32 / 260.0))
}

/// Desktop's `FocusScope.activate`: a composer action or a message selection activates the scope of its pane.
fn activates(msg: &UiMessage) -> bool {
    matches!(
        msg,
        UiMessage::Composer(composer::Msg::Edit(_))
            | UiMessage::Message(message::Msg::Click(_))
            | UiMessage::Message(message::Msg::Select(_))
    )
}

/// Where `locate` puts a container in its scrollable.
#[derive(Clone, Copy)]
enum Align {
    /// With the least scroll.
    Nearest,
    Center,
    /// Its top this far under the top of the scrollable, like `virtua`'s `align: "start"` with a negative offset.
    Start(f32),
}

/// Finds the offset of a scrollable that shows a container where `Align` puts it. The offset of the timeline counts
/// from its bottom, because it is anchored there.
///
/// Operations go through the widgets of every window, and each chat window has its own "timeline": it takes the
/// scrollable of the window of the container. It finds nothing when no window shows the container yet, as a window
/// that is still opening.
struct Locate {
    target: iced::widget::Id,
    scroll: &'static str,
    align: Align,
    /// The window whose widgets the operation goes through now, by its [`focus::WindowMark`].
    window: Option<window::Id>,
    /// The scrollables named `scroll`, with their window, bounds, content bounds and offset.
    scrollables: Vec<(Option<window::Id>, iced::Rectangle, iced::Rectangle, f32)>,
    /// The container and its window.
    found: Option<(Option<window::Id>, iced::Rectangle)>,
}

impl Locate {
    fn new(target: iced::widget::Id, scroll: &'static str, align: Align) -> Self {
        Self { target, scroll, align, window: None, scrollables: Vec::new(), found: None }
    }
}

fn locate(target: impl Into<iced::widget::Id>, scroll: &'static str, align: Align) -> Task<UiMessage> {
    iced::advanced::widget::operate(Locate::new(target.into(), scroll, align))
        .then(move |(window, y)| iced::advanced::widget::operate(ScrollIn { window, scroll, y, inside: false }))
}

/// Takes the window of the widgets that follow a [`focus::WindowMark`].
fn window_mark(state: &mut dyn std::any::Any) -> Option<window::Id> {
    state.downcast_ref::<focus::WindowMark>().map(|m| m.0)
}

impl iced::advanced::widget::Operation<(Option<window::Id>, f32)> for Locate {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation<(Option<window::Id>, f32)>)) {
        operate(self)
    }

    fn custom(&mut self, _: Option<&iced::widget::Id>, _: iced::Rectangle, state: &mut dyn std::any::Any) {
        if let Some(window) = window_mark(state) {
            self.window = Some(window);
        }
    }

    fn container(&mut self, id: Option<&iced::widget::Id>, bounds: iced::Rectangle) {
        if id == Some(&self.target) && self.found.is_none() {
            self.found = Some((self.window, bounds));
        }
    }

    fn scrollable(
        &mut self, id: Option<&iced::widget::Id>, bounds: iced::Rectangle, content: iced::Rectangle, at: iced::Vector,
        _: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        if id == Some(&iced::widget::Id::new(self.scroll)) {
            self.scrollables.push((self.window, bounds, content, at.y));
        }
    }

    fn finish(&self) -> iced::advanced::widget::operation::Outcome<(Option<window::Id>, f32)> {
        use iced::advanced::widget::operation::Outcome;
        let Some((window, msg)) = self.found else { return Outcome::None };
        let Some(&(_, view, content, at)) = self.scrollables.iter().find(|s| s.0 == window) else {
            return Outcome::None;
        };
        let max = (content.height - view.height).max(0.0);
        let y = msg.y - content.y;
        let top = match self.align {
            Align::Nearest => at.max(y + msg.height - view.height).min(y),
            Align::Center => y - (view.height - msg.height) / 2.0,
            Align::Start(gap) => y - gap,
        };
        let top = top.clamp(0.0, max);
        let anchored = matches!(self.scroll, "timeline" | "thread-timeline");
        Outcome::Some((window, if anchored { max - top } else { top }))
    }
}

/// A press of the left mouse button.
fn left_press(e: &Event) -> bool {
    matches!(e, Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)))
}

/// A drag of the mouse: where the cursor moved to, or `None` for the release of a button.
pub(crate) fn drag_event(e: &Event) -> Option<Option<Point>> {
    match e {
        Event::Mouse(mouse::Event::CursorMoved { position }) => Some(Some(*position)),
        Event::Mouse(mouse::Event::ButtonReleased(_)) => Some(None),
        _ => None,
    }
}

/// Scrolls the scrollable named `scroll` of `window` to `y`, and not those of the same name in other windows.
struct ScrollIn {
    window: Option<window::Id>,
    scroll: &'static str,
    y: f32,
    inside: bool,
}

impl<T> iced::advanced::widget::Operation<T> for ScrollIn {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation<T>)) {
        operate(self)
    }

    fn custom(&mut self, _: Option<&iced::widget::Id>, _: iced::Rectangle, state: &mut dyn std::any::Any) {
        if let Some(window) = window_mark(state) {
            self.inside = Some(window) == self.window;
        }
    }

    fn scrollable(
        &mut self, id: Option<&iced::widget::Id>, _: iced::Rectangle, _: iced::Rectangle, _: iced::Vector,
        state: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        // Without window marks (the tests' simulator draws no window root), the only window is the one.
        let here = self.inside || self.window.is_none();
        if here && id == Some(&iced::widget::Id::new(self.scroll)) {
            state.scroll_to(operation::AbsoluteOffset { x: Some(0.0), y: Some(self.y) });
        }
    }
}

/// If you can delete a message for everyone, like Desktop's Media window `G`: the chat fully supports deletion, you
/// sent the message, and it is younger than the `delete_max_age` of the network.
fn deletable(st: &BeeperStore, m: &Message) -> bool {
    let rules = st.chat(&m.chat_id).messages;
    rules.delete && m.is_sender == Some(true) && m.is_deleted != Some(true) && MessageRules::young(rules.delete_max_age, &m.timestamp)
}

/// Desktop's `ghe`: the text and the buttons of the delete dialog of messages, or None without buttons. Your messages
/// get "Delete for Everyone" or "Delete for Me" by the deletion mode of their rooms when no message of others is in
/// `ms`, and the messages that the homeserver took get "Remove from Beeper". A deleted message has no buttons.
fn delete_dialog(st: &BeeperStore, ms: &[&Message]) -> Option<(String, Vec<(&'static str, UiMessage)>)> {
    if ms.iter().any(|m| m.is_deleted == Some(true)) {
        return None;
    }
    let (mine, others): (Vec<&Message>, Vec<&Message>) =
        ms.iter().copied().filter(|m| !m.silent()).partition(|m| m.is_sender == Some(true));
    // Desktop's `Vit`.
    let mode = |m: &Message| {
        let rules = st.chat(&m.chat_id).messages;
        match rules.delete {
            true => MessageRules::young(rules.delete_max_age, &m.timestamp).then_some("Delete for Everyone"),
            false => rules.delete_for_me.then_some("Delete for Me"),
        }
    };
    let modes: Vec<Option<&'static str>> = mine.iter().map(|m| mode(m)).collect();
    let label = modes.first().copied().flatten().filter(|&l| others.is_empty() && modes.iter().all(|&m| m == Some(l)));
    let delete = mine.iter().map(|m| UiMessage::Message(message::Msg::Delete(m.chat_id.clone(), m.id.clone()))).collect();
    let mut buttons: Vec<(&'static str, UiMessage)> =
        label.map(|l| (trx(l, "confirmation button"), UiMessage::Commands(delete))).into_iter().collect();
    let removable: Vec<&Message> = ms.iter().copied().filter(|m| !m.silent() && !pending(st, m)).collect();
    if !removable.is_empty() {
        let ids = removable.iter().map(|m| m.id.clone()).collect();
        buttons.push((trx("Remove from Beeper", "confirmation button"), UiMessage::Message(message::Msg::RemoveFromBeeper(ids))));
    }
    let n = mine.len();
    let body = match (removable.is_empty(), n) {
        (false, _) => removal_note(st, &removable),
        (true, 1) => tr("Are you sure you want to delete this message?").into(),
        (true, n) => trn("Are you sure you want to delete %d message?", "Are you sure you want to delete %d messages?", n, &[&n]),
    };
    (!buttons.is_empty()).then_some((body, buttons))
}

/// Desktop's `Git`: where "Remove from Beeper" keeps the messages `ms`, by their chat.
fn removal_note(st: &BeeperStore, ms: &[&Message]) -> String {
    let n = ms.len();
    let c = st.chat(&ms[0].chat_id);
    if ms.iter().any(|m| m.chat_id != c.id) {
        let (one, many) = (
            "Removing it from Beeper keeps it on its original network.",
            "Removing them from Beeper keeps them on their original networks.",
        );
        return trn(one, many, n, &[]);
    }
    let (title, network) = (c.title.trim(), network_name(&c.account_id));
    let ((one, many), args): ((&'static str, &'static str), Vec<&dyn std::fmt::Display>) =
        match (c.account_id == "hungryserv", c.chat_type == "group", title.is_empty()) {
            (true, true, _) => (
                ("Removing it from Beeper keeps it for you and the group.", "Removing them from Beeper keeps them for you and the group."),
                vec![],
            ),
            (true, false, false) => {
                (("Removing it from Beeper keeps it for you and %s.", "Removing them from Beeper keeps them for you and %s."), vec![&title])
            }
            (true, false, true) => (
                (
                    "Removing it from Beeper does not delete it for other people.",
                    "Removing them from Beeper does not delete them for other people.",
                ),
                vec![],
            ),
            (false, true, _) => (
                (
                    "Removing it from Beeper keeps it on %s for you and the group.",
                    "Removing them from Beeper keeps them on %s for you and the group.",
                ),
                vec![&network],
            ),
            (false, false, false) => (
                (
                    "Removing it from Beeper keeps it on %1$s for you and %2$s.",
                    "Removing them from Beeper keeps them on %1$s for you and %2$s.",
                ),
                vec![&network, &title],
            ),
            (false, false, true) => (
                (
                    "Removing it from Beeper keeps it on %s for everyone in this chat.",
                    "Removing them from Beeper keeps them on %s for everyone in this chat.",
                ),
                vec![&network],
            ),
        };
    trn(one, many, n, &args)
}

/// The en-US medium date of a day, like "Oct 17, 2026".
fn medium_date(d: i64) -> String {
    i18n::en_date(i18n::Date::Medium, civil_from_days(d), (0, 0))
}

/// Desktop's `formatRelativeDate`: "Today", a weekday, "Tue, Oct 7", or "Oct 7, 2025" in other years.
fn relative_date(iso: &str) -> String {
    let d = day_num(iso);
    match civil_from_days(d).0 == civil_from_days(today()).0 {
        true => day_label(iso),
        false => medium_date(d),
    }
}

/// Desktop's attachment kind label of a MIME type.
fn file_kind(mime: Option<&str>) -> &'static str {
    match mime.unwrap_or("") {
        m if m.starts_with("audio/") => tr("Audio"),
        "application/pdf" => tr("PDF"),
        m if m.starts_with("text/") => tr("Text"),
        m if m.starts_with("application/") => tr("Document"),
        _ => tr("File"),
    }
}

/// Desktop's file row icon, the name of its Material icon: audio, CSV, zip, or document.
fn file_icon(a: &Attachment) -> &'static str {
    let (mime, name) = (a.mime_type.as_deref().unwrap_or(""), a.file_name.as_deref().unwrap_or("").to_lowercase());
    match () {
        _ if a.attachment_type == "audio" => "audio_file",
        _ if mime == "text/csv" || name.ends_with(".csv") => "csv",
        _ if matches!(mime, "application/zip" | "application/x-zip-compressed" | "multipart/x-zip") || name.ends_with(".zip") => {
            "folder_zip"
        }
        _ => "draft",
    }
}

/// CSS `filter: brightness(k)`.
fn brightness(c: Color, k: f32) -> Color {
    Color { r: c.r * k, g: c.g * k, b: c.b * k, ..c }
}

/// The look of reaction pills: faces also for one reaction (in groups), the colors with and without your reaction and
/// on hover (if it changes), the text and "+N" colors, the ring color and width, and the gap between the pills.
struct PillLook {
    group: bool,
    own: Color,
    /// The gradient of your own reactions under a monochrome theme, `--color-highlight-reaction:
    /// var(--theme-background-gradient)`, instead of `own`.
    own_bg: Option<crate::ui_theme::Backdrop>,
    other: Color,
    hover: Option<Color>,
    fg: (Color, Color),
    ring: (Color, f32),
    gap: f32,
}

static LOGO: std::sync::LazyLock<svg::Handle> =
    std::sync::LazyLock::new(|| svg::Handle::from_memory(include_bytes!("../assets/beeper.svg")));
svg_static!(TAKE_BEEPER, include_bytes!("../assets/take_beeper.svg"));
// Desktop's `MessageErroredIcon`, Material's error_outline.
svg_static!(ERROR_OUTLINE, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M11 15h2v2h-2zm0-8h2v6h-2zm.99-5C6.47 2 2 6.48 2 12s4.47 10 9.99 10C17.52 22 22 17.52 22 12S17.52 2 11.99 2zM12 20c-4.42 0-8-3.58-8-8s3.58-8 8-8 8 3.58 8 8-3.58 8-8 8z"/></svg>"##);
// Desktop's `BookmarkIcon` of the general icons.
svg_static!(BOOKMARK_ICON, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 14"><path d="M3.5 0.5H10.5C11.3284 0.5 12 1.17157 12 2V13.0625C12 13.2499 11.8949 13.4215 11.7279 13.5068C11.5608 13.5921 11.36 13.5767 11.2081 13.4669L7 10.4272L2.79188 13.4669C2.64 13.5767 2.43918 13.5921 2.27212 13.5068C2.10506 13.4215 2 13.2499 2 13.0625V2C2 1.17157 2.67157 0.5 3.5 0.5Z"/></svg>"##);
// Desktop's `OutlineClock`, the message reminder indicator.
svg_static!(OUTLINE_CLOCK, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path fill-rule="evenodd" clip-rule="evenodd" d="M2.5 10a7.5 7.5 0 1114.999 0A7.5 7.5 0 012.5 10zM10 1a9 9 0 100 17.999A9 9 0 0010 1zm.75 4.5a.75.75 0 00-1.5 0V10c0 .242.116.469.314.61l3.5 2.5a.75.75 0 00.871-1.22L10.75 9.613V5.5z"/></svg>"##);
// Desktop's Material `moon_stars`, its `snoozed-space` icon on Linux.
svg_static!(MOON_STARS, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 -960 960 960"><path d="M600-640 480-760l120-120 120 120-120 120Zm200 120-80-80 80-80 80 80-80 80ZM483-80q-84 0-157.5-32t-128-86.5Q143-253 111-326.5T79-484q0-146 93-257.5T409-880q-18 99 11 193.5T520-521q71 71 165.5 100T879-410q-26 144-138 237T483-80Zm0-80q88 0 163-44t118-121q-86-8-163-43.5T463-465q-61-61-97-138t-43-163q-77 43-120.5 118.5T159-484q0 135 94.5 229.5T483-160Zm-20-305Z"/></svg>"##);
// Desktop's `BeeperIcon` of the networks icons.
svg_static!(BEEPER_ICON, br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 15"><path fill-rule="evenodd" clip-rule="evenodd" d="M0.350037 5.29941C0.350037 2.76021 2.33427 0.649414 4.84524 0.649414H8.75483C11.2658 0.649414 13.25 2.76021 13.25 5.29941C13.25 6.61227 12.7229 7.80414 11.8693 8.65264L7.23829 13.8348C6.60047 14.5486 5.42971 13.9544 5.62929 13.0182L6.2835 9.94942H4.84524C2.33427 9.94942 0.350037 7.83862 0.350037 5.29941ZM4.84524 2.14941C3.21937 2.14941 1.85004 3.5308 1.85004 5.29941C1.85004 7.06803 3.21937 8.44941 4.84524 8.44941H8.13699L7.54101 11.245L10.7824 7.61781L10.7997 7.60083C11.382 7.02833 11.75 6.2123 11.75 5.29941C11.75 3.5308 10.3807 2.14941 8.75483 2.14941H4.84524Z"/></svg>"##);

/// Desktop's `hasOlderMessages`: the chat has events before its first loaded page, or a member chat of a merged chat
/// does.
fn has_older(st: &BeeperStore, chat: &Chat) -> bool {
    let members = st.members(st.chat_idx(&chat.id));
    let older = |c: &Chat| c.older != Older::Start;
    st.matrix.is_some() && if members.is_empty() { older(chat) } else { members.iter().any(|&i| older(&st.chats[i])) }
}
// Desktop's QR code of `https://www.beeper.com/download`.
svg_static!(APP_QR, include_bytes!("../assets/app_qr.svg"));

pub fn short_title(c: &Chat) -> &str {
    let first_word = c.chat_type != "group" && c.title.chars().any(char::is_alphabetic);
    if first_word {
        c.title.split_whitespace().next().expect("a letter")
    } else {
        &c.title
    }
}

/// The SVG `h` at `size` px in `color`, whose alpha the vendored renderers apply over the coverage (#912).
fn tinted<'a>(h: &svg::Handle, size: f32, color: Color) -> El<'a> {
    svg(h.clone()).width(size).height(size).style(tint(color)).into()
}

/// The style of an SVG in `color`, for the rotated, faded or oblong SVGs that `tinted` does not draw.
fn tint(color: Color) -> impl Fn(&Theme, svg::Status) -> svg::Style {
    move |_, _| svg::Style { color: Some(color) }
}

static THEME_ART: std::sync::LazyLock<[svg::Handle; 3]> = std::sync::LazyLock::new(|| {
    let light = THEME_WINDOW.replace("WIN", "#f5f5f7").replace("LINE", "#d9d9de");
    let dark = THEME_WINDOW.replace("WIN", "#1f1f23").replace("LINE", "#3a3a41");
    let svg_of = |body: String| {
        let doc = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 96 61"><defs><linearGradient id="l" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#36c5f4"/><stop offset="1" stop-color="#6b4ff0"/></linearGradient><linearGradient id="d" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#7a2fe0"/><stop offset="1" stop-color="#160c2e"/></linearGradient><clipPath id="r"><path d="M54 0h42v61H38z"/></clipPath></defs>{body}</svg>"##
        );
        svg::Handle::from_memory(doc.into_bytes())
    };
    [
        svg_of(format!(r##"<rect width="96" height="61" rx="6" fill="url(#l)"/>{light}"##)),
        svg_of(format!(r##"<rect width="96" height="61" rx="6" fill="url(#d)"/>{dark}"##)),
        svg_of(format!(
            r##"<rect width="96" height="61" rx="6" fill="url(#l)"/>{light}<g clip-path="url(#r)"><rect width="96" height="61" rx="6" fill="url(#d)"/>{dark}</g>"##
        )),
    ]
});

/// Desktop's `.theme-button`s. The current one is `disabled`, and the others take the focus without showing it
/// (`button { outline: 0 }`).
fn theme_cards<'a>(app: &BeeperGuiApp, current: ThemeChoice) -> El<'a> {
    let p = &app.pal;
    let cards = ThemeChoice::ALL.iter().zip(THEME_ART.iter()).map(|(&t, art)| {
        let on = t == current;
        let edge = if on { p.accent } else { CLEAR };
        let img = container(svg(art.clone()).width(96).height(61)).padding(2).style(bordered_box(CLEAR, edge, 2.0, 8.0));
        let fg = if on { Color::WHITE } else { p.strong };
        let label = container(txt(t.label(), 13.0).color(fg)).padding([3, 10]).style(fill_box(edge, 12.0));
        let pick = UiMessage::Settings(settings::Msg::SelectTheme(t));
        let card = button(column![img, label].spacing(6).align_x(Center))
            .padding(pad(7.0, 13.0, 9.0, 13.0))
            .style(btn_style([CLEAR, p.hover, CLEAR], [p.strong; 3], 8.0))
            .on_press_maybe((!on).then_some(pick.clone()));
        match on {
            true => card.into(),
            false => app.target(app.settings_window, format!("theme-{t:?}"), card, focus::Keys::press(pick), focus::Look::Hidden),
        }
    });
    container(Row::with_children(cards).spacing(4)).center_x(Fill).padding([14, 0]).into()
}

/// Desktop's label of a duration option such as "10 seconds".
fn duration(n: usize, unit: &str) -> String {
    match unit {
        "second" | "seconds" => trn("%d second", "%d seconds", n, &[&n]),
        "seconds (disabled)" => trn("%d second (disabled)", "%d seconds (disabled)", n, &[&n]),
        "ms" => trf("%d ms", &[&n]),
        "ms (disabled)" => trf("%d ms (disabled)", &[&n]),
        "minute" | "minutes" => trn("%d minute", "%d minutes", n, &[&n]),
        "day" | "days" => trn("%d day", "%d days", n, &[&n]),
        "month" | "months" => trn("%d month", "%d months", n, &[&n]),
        "year" | "years" => trn("%d year", "%d years", n, &[&n]),
        _ => panic!("no unit {unit}"),
    }
}

fn pref_row<'a>(p: &Palette, title: impl ToString, desc: Option<&str>, extra: Option<El<'a>>, control: El<'a>) -> El<'a> {
    let title = title.to_string();
    let label: El<'a> = match extra {
        // `overflow-wrap: anywhere` and `min-width: 0`: a label that the control squeezes breaks inside its words.
        None => txt(title, 13.0).color(p.text).wrapping(iced::widget::text::Wrapping::WordOrGlyph).into(),
        Some(extra) => {
            let space = text_width(" ", 13.0, Weight::Normal);
            let words = title.split(' ').map(|w| txt(w.to_string(), 13.0).color(p.text).into());
            let extra = container(extra).padding(Padding::ZERO.left(6.0 - space));
            Row::with_children(words).push(extra).spacing(space).align_y(Center).wrap().into()
        }
    };
    let head = row![container(label).width(Fill), control];
    // `.label-wrapper label`: `padding: 1em` of the 13 px body text, in rem.
    column![head.spacing(6).align_y(Center).padding(rem(13.0))]
        .push(desc.map(|d| {
            let paras = d.split("\n\n").map(|t| txt(t.to_string(), 13.0).line_height(lh(18.0)).color(p.sub).into());
            Column::with_children(paras).spacing(13).padding(Padding::new(rem(13.0)).top(0.0))
        }))
        .into()
}

fn group<'a>(p: &Palette, title: Option<&str>, rows: Vec<El<'a>>) -> El<'a> {
    let card = container(Column::with_children(rows)).width(Fill).padding(1).style(bordered_box(p.prefs_group, p.prefs_border, 1.0, 8.0));
    column![].push(title.map(|t| container(txt(t.to_string(), 13.0).color(p.muted)).padding([0, 13]))).push(card).spacing(6).into()
}

/// ProseMirror's history of the composer: the texts before the edit groups, and the undone texts.
#[derive(Default)]
pub struct History {
    undo: Vec<String>,
    redo: Vec<String>,
    /// The time and new range of the last edit; an edit later than 100 ms or not next to it starts a new group.
    last: Option<(std::time::Instant, std::ops::Range<usize>)>,
}

/// Desktop's composer pickers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picker {
    Gif,
    Sticker,
    Audio,
}

/// The open chat of a window, with its composer and its menus.
#[derive(Default)]
pub struct Pane {
    pub selected_chat_id: Option<String>,
    /// Desktop's composer `attachments`.
    pub attachments: Vec<PendingMedia>,
    /// The pending attachment with the keyboard focus, and the one whose Quick Look shows (Desktop's `C_t`).
    pub att_focus: Option<usize>,
    pub quick_look: Option<usize>,
    pub composer_links: Vec<(String, LinkState)>,
    pub message_menu: Option<(String, Point)>,
    /// The Remind Me submenu of the message menu is open.
    pub remind_sub: bool,
    /// The text selected when the message menu opened, which turns it into the menu for the selection.
    pub menu_selection: Option<String>,
    /// The `href` of the link whose right click opened the message menu: an `https://` or `mailto:` one.
    pub menu_link: Option<String>,
    /// The message menu is Desktop's video menu, from a right click on the video.
    pub video_menu: bool,
    /// The message menu is from a right click on a shown image (Desktop's `selectedImage`).
    pub menu_image: bool,
    /// The quoted message whose right click opened the message menu (Desktop's `selectedLinkedMessage`).
    pub menu_linked: Option<String>,
    /// The name and the image of the custom emoji whose right click opened the message menu, inline or a reaction,
    /// for Desktop's "Add :%s: to Custom Emoji".
    pub menu_emoticon: Option<(String, String)>,
    /// The messages of the gallery whose menu is open.
    pub gallery_menu: Vec<String>,
    /// The reactions list of the messages of a gallery, at a point, from the gallery menu.
    pub gallery_reactions: Option<(Vec<String>, Point)>,
    /// The composer context menu, with the misspelled word and its suggestions.
    pub edit_menu: Option<(Point, Option<Typo>)>,
    /// The selected messages, and the message that a Shift click selects from.
    pub selected_msgs: Vec<String>,
    pub msg_anchor: Option<String>,
    pub show_attach_menu: bool,
    /// The button of the composer row with the keyboard focus, which Tab gives it.
    pub key_focus: focus::Focus<composer::Stop>,
    /// Desktop's `visiblePicker`.
    pub picker: Option<Picker>,
    /// The sticker packs of the open sticker picker, until they load, and its selected tab: Recent (`None`) or a pack.
    pub stickers: Option<Result<Vec<StickerPack>, String>>,
    pub sticker_tab: Option<Option<String>>,
    /// The URL and text of the formatting menu's link dialog.
    pub link_dialog: Option<(String, String)>,
    pub emoji: Option<emoji::Picker>,
    pub composer: text_editor::Content,
    pub reply_to_message_id: Option<String>,
    pub editing_message_id: Option<String>,
    pub expanded_history_msg_id: Option<String>,
    /// Desktop's `unclampedMessages`: the long messages whose "Show more" is open.
    pub unclamped: HashSet<String>,
    /// The messages whose spoilers were clicked open (Desktop's `.spoiler.clicked`).
    pub spoilers: HashSet<String>,
    /// The GIFs that their play button started while "Autoplay GIFs" is off, by message and attachment, from when.
    pub played_gifs: HashMap<(String, usize), std::time::Instant>,
    /// The link preview images that their play button started, by message and image URL, from when.
    pub played_links: HashMap<(String, String), std::time::Instant>,
    pub hovered_msg: Option<String>,
    /// When `hovered_msg` began, and when the pointer entered its flyover, for the flyover's staggered reveal.
    pub hover_msg_at: Option<std::time::Instant>,
    pub flyover_at: Option<std::time::Instant>,
    /// What the view of the flyover found: the `hover_msg_at` and `flyover_at` that it drew, and when its last item is
    /// in and its quick reactions take clicks, or `None` without items.
    pub flyover_end: std::cell::Cell<Option<message::FlyoverEnd>>,
    /// The selected emoji autocomplete row.
    pub suggest: usize,
    pub history: History,
    /// The composer text where Escape closed the emoji autocomplete.
    pub suggest_hidden: Option<String>,
    /// After an emoticon replacement: the new text, and the typed text and caret that Backspace restores.
    pub emoticon: Option<(String, String, usize)>,
    /// The first message IDs of the expanded membership event groups.
    pub open_members: HashSet<String>,
    /// The membership event group that opened because the selection went into it.
    pub auto_members: Option<String>,
    pub size: Size,
    pub send_later: Option<(i64, bool)>,
    /// Desktop's `composeTargetID` of a merged chat, and whether the switcher pinned it (`!shouldAutoUpdateTarget`).
    /// An unpinned target holds while the composer has a draft (`hasBlockingComposerContent`).
    pub compose_target: Option<(String, bool)>,
    /// Desktop's `MergeSuggestionBanner` showed when the chat opened.
    pub merge_banner: bool,
    /// Desktop's `TargetSwitcherNudge` showed when the merged chat opened.
    pub nudge: bool,
    /// Desktop's `ScheduledMessages` state: collapsed and collapsible.
    pub sched_fold: (bool, bool),
    pub sched_menu: Option<(Vec<String>, bool, Point)>,
    /// Desktop's `openReplyThread`: the message whose reply chain shows over the timeline.
    pub reply_thread: Option<String>,
    /// When the reply chain last opened, for its fade-in.
    pub reply_opened: Option<std::time::Instant>,
    /// Desktop's `carouselState` of the window of the pane. A thread pane keeps none: its window's carousel shows it.
    pub(crate) carousel: Option<Carousel>,
    /// Desktop's detached `ThreadInfoBrowserWindow`: the window shows only the Chat Info of its chat.
    pub(crate) info: bool,
    /// Desktop's `BlockedUserInfoBrowserWindow` (`DCt`) of an `info` window: Chat Info without its actions, and Done.
    pub(crate) blocked_sheet: bool,
    pub top: TopOfThread,
    timeline: vlist::VList,
    thread_list: vlist::VList,
    /// The messages of the conversation and their rows, with what they were made from.
    rows: std::cell::RefCell<Option<(message::RowsKey, Rc<Rows>)>>,
    /// The mention pills of the composer text, which Desktop sends as `mentionedUserIDs`.
    pub mentions: Vec<Mention>,
    /// The custom emoji that the autocomplete or the picker put in the composer as ":name:", Desktop's
    /// `customEmoji` nodes, which go out as `#[name](url)`.
    pub emoticons: Vec<beeper_core::codec::Emoticon>,
    /// Desktop's `pendingMessageDraft`: the composer state that an edit puts aside. Set while `editing_message_id` is.
    pub stash: Option<Stash>,
    /// The composer changed after the last save of the draft. Desktop saves it at most every 5 seconds.
    pub draft_due: bool,
    /// The draft of the open chat when it opened, which the chat list shows (see `listed_draft`).
    pub listed_draft: Option<String>,
    /// Desktop's `ScrollToBottom`: whether you scrolled up from the bottom of the timeline, and since when.
    pub scrolled_up: Option<(bool, std::time::Instant)>,
    /// Desktop's `preventAutoMarkAsRead`: a "Mark as Unread" from a message keeps the open chat unread until you
    /// leave it (`onThreadDeselected`).
    pub keep_unread: bool,
    /// When the last smooth scroll to the bottom of the timeline started (see [`timeline::Hold`]).
    pub glide: Option<std::time::Instant>,
    /// Desktop's `unreadDividerMessageSortKey`: the message after the read position of the chat when it opened,
    /// which keeps the "New" divider in place while the chat is read.
    pub unread_divider: Option<String>,
    /// Desktop's `ThreadedRepliesView`: the root of the thread that this pane shows in place of the chat.
    pub thread_root: Option<String>,
    /// Desktop's `openThreadedReplies`: the pane of the open thread, at the right of the chat.
    pub thread: Option<Box<Pane>>,
    /// Desktop's `broadcastOutsideThread` of the thread composer: "Also send to chat".
    pub broadcast: bool,
    /// The "More Options" menu of the thread pane.
    pub thread_menu: Option<Point>,
    /// Desktop's `replyThreadDividerOnOpen`: the read mark of the thread when the pane opened.
    pub thread_divider: Option<String>,
    /// Desktop's active `FocusScope`: the thread pane takes the message keys. The open of the pane, a composer
    /// action or a message selection in the pane activates it, and one in the chat activates the chat.
    pub thread_focus: bool,
}

impl Pane {
    /// The id of the scrollable of the timeline of the pane.
    fn scroll_id(&self) -> &'static str {
        if self.thread_root.is_some() {
            "thread-timeline"
        } else {
            "timeline"
        }
    }

    /// Desktop's `startEditMessageCommon`: puts the composer state aside, unless an edit already did, and edits `mid`.
    fn start_edit(&mut self, mid: String, text: &str, mentions: Vec<Mention>) {
        if self.editing_message_id.is_none() {
            self.stash = Some(Stash {
                text: self.composer.text(),
                reply_to: self.reply_to_message_id.take(),
                attachments: std::mem::take(&mut self.attachments),
                links: std::mem::take(&mut self.composer_links),
                send_later: self.send_later.take(),
                mentions: std::mem::take(&mut self.mentions),
                since: std::time::Instant::now(),
            });
        }
        self.editing_message_id = Some(mid);
        let text = composer::stored_text(self, text);
        self.composer = composer_with(&text);
        self.mentions = mentions;
    }

    /// Desktop's `restoreDraftState`: ends the edit and puts the composer state back.
    fn end_edit(&mut self) {
        let s = self.stash.take().expect("an edit stashed the composer");
        self.editing_message_id = None;
        self.composer = composer_with(&s.text);
        (self.reply_to_message_id, self.attachments, self.composer_links) = (s.reply_to, s.attachments, s.links);
        self.send_later = s.send_later;
        self.mentions = s.mentions;
    }

    /// Desktop's `getMessageSendOptions`: the quoted message, else the message of the open reply chain.
    fn reply_target(&mut self) -> Option<String> {
        self.reply_to_message_id.take().or_else(|| self.reply_thread.clone())
    }

    /// The thread of a send from the pane: the root of a thread pane, and its "Also send to chat".
    fn send_thread(&self) -> Option<(String, bool)> {
        self.thread_root.clone().map(|root| (root, self.broadcast))
    }
}

/// The tab, the filters, the space and the space view account of a chat list.
type ListKey = (InboxTab, u8, Option<String>, Option<String>);

/// The timer of a debounce: a newer timer replaces it. The replaced timer is aborted, as its message would find a newer
/// change and do nothing, but would still build the view again and draw a frame.
#[derive(Default)]
pub(crate) struct Debounce(Option<iced::task::Handle>);

impl Debounce {
    /// `msg` after `wait`, in place of the message of the timer before.
    pub(crate) fn after(&mut self, wait: Duration, msg: UiMessage) -> Task<UiMessage> {
        let (task, handle) = Task::perform(async move { tokio::time::sleep(wait).await }, move |()| msg).abortable();
        self.cancel();
        self.0 = Some(handle);
        task
    }

    /// Aborts the timer, after a change that its message would find newer.
    pub(crate) fn cancel(&mut self) {
        if let Some(old) = self.0.take() {
            old.abort();
        }
    }
}

/// The debounces of the app.
#[derive(Default)]
pub(crate) struct Timers {
    window_state: Debounce,
    header: Debounce,
    lookup: Debounce,
    members: Debounce,
    gifs: Debounce,
    username: Debounce,
    emoji: Debounce,
    media: Debounce,
    /// The "Copy to Clipboard" again of the Recovery Key window.
    key_copied: Debounce,
}

/// Values that views compute from the store, kept until the next write to the store.
#[derive(Default)]
struct Memo {
    generation: std::cell::Cell<u64>,
    /// The chat list by tab, filters and account, as indices of `chats`.
    lists: std::cell::RefCell<HashMap<ListKey, Rc<[usize]>>>,
    /// The last chat list of each tab, filters and account, from any store generation, where the next sort starts.
    last: std::cell::RefCell<HashMap<ListKey, Rc<[usize]>>>,
    counts: std::cell::RefCell<HashMap<String, usize>>,
    /// The virtual list keys of the chat rows by tab, filters and account.
    keys: std::cell::RefCell<HashMap<ListKey, Rc<[u64]>>>,
    /// All chats newest first.
    by_activity: std::cell::RefCell<Option<Rc<[usize]>>>,
    /// The command bar finds for a query, its filters and its room.
    hits: std::cell::RefCell<Option<(HitsKey, Hits)>>,
    /// The unread threads of all chats, as the chat index and the root.
    threads: std::cell::RefCell<Option<Threads>>,
    /// The merge suggestion of each chat that a view showed, kept until the chats change (`chat_changes`) or
    /// blocking turns on or off.
    suggestions: std::cell::RefCell<Suggestions>,
    /// The chats that the space bar counts: unread, not archived nor requests, listed, and notifying.
    counted: std::cell::RefCell<Option<Rc<[usize]>>>,
}

/// The `chat_changes` and blocking that the merge suggestions of each chat were found with.
type Suggestions = ((u64, bool), HashMap<String, Option<merge_suggest::Suggestion>>);

/// The query, the filters, the room and the partial matches of a command bar search.
type HitsKey = (String, SearchFilters, Option<String>, bool);

/// What a command bar search finds in Desktop's sections: the chats by title and by member as indices of `chats`,
/// and the bookmarks, the media and the text messages, newest first.
#[derive(Default)]
struct Found {
    chats: Vec<usize>,
    in_groups: Vec<usize>,
    bookmarks: Vec<Message>,
    media: Vec<Message>,
    messages: Vec<Message>,
}

type Hits = Rc<Found>;

pub struct BeeperGuiApp {
    pub pane: Pane,
    /// The chat windows and their panes.
    chat_windows: Vec<(window::Id, Pane)>,
    /// The space windows by the rail space they show, with their chat lists. Each also has a pane in
    /// `chat_windows`.
    space_windows: Vec<(window::Id, String, chat_list::ListState)>,
    /// Desktop's `AttachmentCarouselBrowserWindow` ("Media in %s") of a thread window, as (window, thread window).
    /// Each also has a pane in `chat_windows`, without a chat, whose carousel it shows.
    carousel_windows: Vec<(window::Id, window::Id)>,
    /// The chat window that `view` is drawing, so `pane` gives its pane.
    drawing: std::cell::Cell<Option<window::Id>>,
    /// `view` draws the thread pane of the drawn pane.
    drawing_thread: std::cell::Cell<bool>,
    /// Desktop's `threadedRepliesPaneFraction`: the part of the chat area that the thread pane takes.
    thread_fraction: f32,
    /// Desktop's `openThreadedReplies` of each chat: the root of the thread pane that the chat shows when you come back.
    open_threads: HashMap<String, String>,
    /// The width of the chat area at the last draw, where a drag of the thread pane edge starts.
    thread_area: std::cell::Cell<f32>,
    /// The thread pane edge follows the pointer.
    thread_drag: bool,
    /// Desktop's `rightPaneView` of `UNREAD_THREADS`.
    unread_view: bool,
    /// The menu of the "Unread threads" pill.
    unread_menu: Option<Point>,
    pub store: SharedStore,
    pub os: OsKind,
    pub display_server: DisplayServerKind,
    /// The main window is hidden in the tray.
    pub hidden: bool,
    /// The windows that hid on Wayland, each with the settings, in screen pixels, to open it again under its ID.
    /// winit cannot hide a window there, where Electron's `hide` unmaps the window, so the app closes it in iced and
    /// keeps all its state.
    pub unmapped: Vec<(window::Id, window::Settings)>,
    /// The settings, in screen pixels and without the icon, that the open windows opened with on Wayland, to open
    /// them again after they hide.
    opened: Vec<(window::Id, window::Settings)>,
    /// The widget that had the keyboard focus when the main window hid on Wayland, to focus it again in the new one.
    unmapped_focus: Option<iced::widget::Id>,
    /// The activation token of the later launch or the notification that shows a window next, which raises it on
    /// Wayland.
    pub(crate) activation_token: Option<String>,
    /// The unread count and window state last sent to the tray and the app badge, and whether they can be stale.
    tray_sent: (Option<(u32, bool)>, bool),
    pub system_dark: bool,
    pub dark: bool,
    pub zoom: f32,
    zoom_drag: Option<f32>,
    /// GNOME's text scaling on Wayland that the windows have; see [`TEXT_SCALE`].
    pub text_scale: f32,
    /// The windows that opened maximized, to maximize again once the window manager places them.
    maximize_when_placed: Vec<window::Id>,
    pub pal: Palette,
    /// The chat list of the main window, or of the space window whose messages `update` handles.
    pub list: chat_list::ListState,
    /// The requests that the Requests view last marked as seen.
    seen_requests: Vec<String>,
    /// The chat of the main window, since when it is selected, and whether its dwell counted.
    dwell: Option<(String, std::time::Instant, bool)>,
    /// The Picture in Picture window and the message of its video, and a video that should go there.
    pip: Option<(window::Id, String)>,
    pip_wanted: bool,
    /// The video went to Picture in Picture from the video menu, so it stays there while its chat is open.
    pip_manual: bool,
    /// Where the video menu of the Picture in Picture window is open.
    pip_menu: Option<Point>,
    pub hotkey_query: String,
    pub hotkey_rec: Option<HotkeyRec>,
    pub profile: profile::ProfileForm,
    /// The search text of the open Keyboard Shortcuts list, and whether the list scrolled down.
    pub hotkeys_modal: Option<String>,
    /// Desktop's `FileDropOverlay` shows, and Shift was down at a drop, so the dropped files are sent.
    dropping: bool,
    drop_send: bool,
    /// The files of a drop so far: winit gives each file of a drop in its own event, and Desktop's `onDrop` attaches
    /// them all at once.
    dropped: Vec<std::path::PathBuf>,
    hotkeys_scrolled: bool,
    /// Chats picked by Begin Selecting; selection mode is on while this is not empty.
    pub selection: Vec<String>,
    /// Desktop's chat selection mode from Select Chats, before the first chat is picked.
    select_mode: bool,
    /// The open selection bar menu (Remind Me or More) and the x of its button.
    selection_menu: Option<(u8, f32)>,
    chat_sub: Option<u8>,
    /// The reminder time each message was last reminded of.
    reminded: HashMap<String, i64>,
    /// Desktop's `snoozeStore.clockMs`: when the ended snoozes were last checked.
    snooze_clock: i64,
    pub search_room: Option<String>,
    pub search_filters: SearchFilters,
    pub search_select: Option<(usize, iced::Rectangle)>,
    /// The open menu of a `native` select.
    native_select: Option<select::Open>,
    cursor: std::cell::Cell<Point>,
    forward: Option<Forward>,
    media_window: Option<MediaWindow>,
    /// `update` handles, or `view` draws, the Media window, whose carousel is its viewer.
    in_media: std::cell::Cell<bool>,
    /// On X11 the copied image stays available only while its clipboard lives.
    image_clipboard: Option<arboard::Clipboard>,
    /// Desktop's `pendingButtonIDs`: the action buttons whose callback runs, as (message, button).
    pressing: HashSet<(String, String)>,
    emoji_gen: u32,
    emoji_hovered: [bool; 2],
    booted: String,
    focused: bool,
    /// Desktop's `idleState`: 5 minutes passed without input (see [`idle`]).
    pub(crate) idle: bool,
    notified: HashSet<String>,
    /// The failed sends that Retry sent again: Desktop shows their error again when they fail again.
    retried: HashSet<String>,
    /// The sends whose "taking longer than expected" toast showed.
    slow_sends: HashSet<String>,
    notifications: HashMap<u32, (String, String)>,
    pending: notify::Pending,
    pub gif_query: String,
    pub gifs: Vec<KlipyGif>,
    pub gif_loading: bool,
    pub gif_error: Option<String>,
    /// Desktop's `paginationPos` of the next page, which is empty after the last page.
    pub gif_next: String,
    /// Desktop's selected GIF of the arrow keys.
    pub gif_sel: Option<usize>,
    /// The offset and the width of the GIF carousel.
    gif_view: (f32, f32),
    pub command_palette_query: String,
    pub cmd_bar_commands_mode: bool,
    pub cmd_submenu: Option<commands::SubMenu>,
    /// The Remind Me submenu's "If no reply" choice.
    pub cmd_no_reply: bool,
    /// The highlighted command.
    pub cmd_index: usize,
    /// The search row of the arrow keys or the pointer; `None` highlights the first row that is not a heading.
    pub search_index: Option<usize>,
    /// Desktop's `expandedCategories`: the search sections that show more.
    pub search_expanded: HashSet<&'static str>,
    /// Desktop's `recentSearches`: the searches with filters that the bar closed on, the newest first.
    pub recent_searches: Vec<(String, SearchFilters)>,
    /// Desktop's `partialMatchesEnabled` of the message search.
    pub search_partial: bool,
    /// Desktop's `lastArchivedThread`: the chat that was archived or unarchived last.
    last_archived: std::cell::RefCell<Option<String>>,
    pub creating_chat: Option<u32>,
    pub new_chats: Vec<NewChat>,
    command_list: vlist::VList,
    memo: Memo,
    /// The room of a direct chat that the bridge made, to select when it syncs, and the quote for its composer.
    pub pending_dm: Option<(String, Option<String>)>,
    /// Desktop's "Send a link to %s" of Settings > Devices: the account that sends, and the chat with yourself on it
    /// once the bridge made it.
    pub(crate) link_to: Option<(String, Option<String>)>,
    /// The phone number that the link went to, and when, for Desktop's "Link sent to %s" of 3 s.
    pub(crate) link_sent: Option<(String, std::time::Instant)>,
    /// The account of the link that the dropdown picked, and whether the dropdown shows.
    pub(crate) link_pick: (Option<String>, bool),
    /// The bridge provisioning capabilities of the chat accounts.
    pub caps: HashMap<String, serde_json::Value>,
    /// The expanded New Chat contact and its networks.
    pub contact_networks: Option<(String, Networks)>,
    /// The networks of the typed identifier, by "lookup:" and the query.
    pub new_chat_lookup: Option<(String, Networks)>,
    /// Desktop's `Connections` of New Chat: the query, the accounts that still search, and the users found.
    pub new_chat_search: Option<(String, usize, People)>,
    pub new_chat_results_expanded: bool,
    pub new_chat_account: Option<String>,
    pub new_chat_accounts_open: bool,
    pub new_chat_query: String,
    pub new_chat_expanded: bool,
    pub new_chat_chats_expanded: bool,
    pub join_matrix_mode: bool,
    /// The Encrypted toggle of the "Room encryption" step of the open New Chat draft.
    pub group_encrypted: bool,
    /// Desktop's `matrixRoomJoin` of the Join a Matrix room view: a join is going on, and the error of the last one.
    join_room: (bool, Option<String>),
    pub devices: Option<Result<Vec<DeviceInfo>, String>>,
    pub confirm: Option<Confirm>,
    /// Desktop's `loading` of the device list: a logout of another device runs.
    devices_busy: bool,
    /// The "Report spam" checkbox of the Block dialog.
    report_spam: bool,
    mods: keyboard::Modifiers,
    /// Desktop's `TimeSuggestionsPreference`: the add input and the drag of its list.
    time_edit: time_suggestions::TimeEdit,
    audio: voice::Player,
    recorder: Option<record::Recorder>,
    talk: Option<record::Talk>,
    queued: Vec<Queued>,
    /// The system microphone and the other inputs, listed when General settings open.
    mics: Option<Result<(String, Vec<String>), String>>,
    pub show_command_palette: bool,
    pub active_settings_tab: SettingsTab,
    pub settings_query: String,
    /// A settings slider being dragged, and its value, which Desktop saves when the drag ends.
    pub settings_slider: Option<(&'static str, u8)>,
    /// The focused row of the settings search results, and the last opened one.
    settings_focus: usize,
    /// The settings search has the keyboard focus, which shows Desktop's suggestions while it is empty.
    settings_search_on: bool,
    settings_pick: Option<SettingsHit>,
    /// The pref that a search result opened, which flashes for 2 s.
    pref_flash: Option<(&'static str, std::time::Instant)>,
    pub networks: networks::Networks,
    /// "Get the app" in Settings > Devices shows the QR code.
    app_qr: bool,
    storage: StoragePage,
    integrations: IntegrationsPage,
    token_ask: Option<TokenAsk>,
    /// The account of Desktop's account page in Settings > Accounts.
    pub account_page: Option<String>,
    pub show_right_panel: bool,
    pub quick_look_target: Option<(String, String)>,
    quick_open: bool,
    pub hovered_chat: Option<String>,
    /// When `hovered_chat` began, and the row the pointer last left with when, for the fade of the hover actions.
    hover_at: Option<std::time::Instant>,
    unhovered: Option<(String, std::time::Instant)>,
    pub flash: Option<(String, std::time::Instant)>,
    /// Desktop's `BrandTypingIndicator` of each chat as it shows (`true`) or hides: who types, and since when.
    typing_shown: HashMap<String, (Vec<String>, bool, std::time::Instant)>,
    /// Desktop's `stopTypingTimeout` of each chat, which the composers of the chat, of its threads and of its windows
    /// share: the chats with a typing notice, and the time of their last key.
    typing: HashMap<String, std::time::Instant>,
    last_click: Option<(String, std::time::Instant)>,
    /// While `cycling`, a selection does not reorder the history of the opened chats.
    cycling: bool,
    pub status_banner: String,
    /// A 1:1 call is in progress: the in-call bar with the mute and end controls shows.
    in_call: bool,
    /// The call's microphone is muted.
    muted: bool,
    /// The text of Desktop's toast with a "Relaunch app" button, after a change that needs a relaunch.
    relaunch_toast: Option<&'static str>,
    /// The newer release the last update check found: the toast offers it, and Skip dismisses it.
    pending_update: Option<beeper_core::update::UpdateCheck>,
    /// "Quit Beeper when closing the main window" as it was at launch: Desktop's main process reads `quit_on_close`
    /// from the user config once, so a change takes effect after a relaunch.
    quit_on_close: bool,
    /// Desktop's backup banner of the recovery key was clicked in this session.
    key_banner_closed: bool,
    /// The newest toast with its icon and buttons, shown only while the banner still is the text it was made for.
    toast: Option<Toast>,
    /// The earlier toasts of Desktop's `toasts-list` that still show above the newest, each with the time it showed.
    older_toasts: Vec<(Toast, Duration)>,
    /// The nudges that came in and went out, and the shake of the timeline.
    nudges: nudge::Nudges,
    /// Desktop's confetti window while it shows.
    confetti: Option<confetti::Confetti>,
    /// Desktop's `redactedMode`, which lasts until the app quits.
    redacted: bool,
    /// How many times the newest toast was dismissed, so that a dismissed toast does not move up.
    toast_dismissals: u32,
    /// Desktop's action stack `Jv`: what each action did and the message that undoes it.
    undo_stack: Vec<(String, UiMessage)>,
    /// What the shown "Undo:" toast undid.
    undo_note: Option<String>,
    /// The toast text the timeout counts for, whether the pointer is on it, and the time it showed.
    toast_clock: (String, bool, Duration),
    /// Chromium's `navigator.onLine`.
    online: bool,
    /// The pointer is on the "Connecting..." status pill, which then names the accounts.
    pill_hover: bool,
    /// A toast that stays until it is replaced, like Desktop's timeout 0.
    sticky_banner: Option<String>,
    /// Desktop's `DownloadMobileApps` toast after the onboarding, which stays until it is closed.
    pub mobile_apps_toast: bool,
    pub sidebar_width: f32,
    /// Whether the hidden space bar floats over the chat list, like Desktop's `account-switcher--floating`.
    rail_float: bool,
    /// Desktop's local `sidebar-hidden`: hides the rail and the chat list.
    pub sidebar_hidden: bool,
    /// When the sidebar last hid or showed, for its slide.
    sidebar_slide: Option<std::time::Instant>,
    pub dragging: bool,
    /// The rail space under the cursor, and where the cursor is in it.
    pub rail_hover: Option<(String, Point)>,
    pub user_hover: UserHover,
    pub rail_drag: Option<RailDrag>,
    /// The rail space of the last press and when, for Desktop's double click that opens a space window.
    rail_press: Option<(String, std::time::Instant)>,
    /// Desktop's header hover (`f` of `Amt`): the member list shows, and the generation of its 500 ms leave delay.
    pub header_hover: (bool, u32),
    /// Desktop's menu bar, which Alt shows: hidden (`None`), shown, or shown with the menu of an index open.
    pub menu_bar: Option<Option<usize>>,
    /// Alt went down with no other key, so that its release toggles the menu bar.
    alt_alone: bool,
    pub pin_hover: Option<String>,
    pub pin_drag: Option<PinDrag>,
    /// The pins that slide into their cells: how far from the cell each started, and when.
    pub pin_slides: HashMap<String, (Vector, std::time::Instant)>,
    /// The columns, the cell width and the row height of the pinned grid that was drawn last.
    pub pin_grid: std::cell::Cell<(usize, f32, f32)>,
    /// The sortable item that the keyboard moves (see [`sortable`]).
    pub key_sort: Option<sortable::KeySort>,
    pub main_window: Option<window::Id>,
    /// The control of each window with the keyboard focus, which Tab gives it (see [`focus`]).
    pub key_targets: HashMap<window::Id, iced::widget::Id>,
    /// The chat window whose message `update` handles, with the pane of the window in `pane`.
    swapped: Option<window::Id>,
    pub settings_window: Option<window::Id>,
    settings_size: Size,
    pub login_window: Option<window::Id>,
    /// Desktop's `ChatThemeBrowserWindow`s and their chats.
    pub theme_windows: Vec<(window::Id, String)>,
    pub labels_windows: Vec<(window::Id, String)>,
    pub poll_windows: Vec<PollDraft>,
    pub label_window: Option<LabelDraft>,
    pub label_settings: Vec<LabelSettings>,
    /// The window that shows the open Delete Label confirm, like Desktop's modal in that window.
    pub delete_in: Option<window::Id>,
    pub spaces_window: Option<SpacesDraft>,
    /// Desktop's merged chat editor (`D3`).
    pub merge_window: Option<merge_editor::MergeDraft>,
    pub group_window: Option<GroupDraft>,
    /// Desktop's Blocked users window.
    blocked_window: Option<window::Id>,
    /// Desktop's How It Works window of the Chat Info behavior menu.
    how_window: Option<window::Id>,
    /// Desktop's Account Nickname windows, one for each account.
    pub nickname_windows: Vec<nickname::NicknameDraft>,
    /// Desktop's windows that open once each, like its modal windows.
    pub(crate) modals: Vec<(window::Id, modals::Modal)>,
    pub add_accounts: Vec<add_account::AddAccount>,
    /// The browser of the cookie logins. The tests find none, so that they never start one.
    pub find_browser: fn() -> Option<std::path::PathBuf>,
    /// The Chat Info group description while it is edited, and whether it shows all of its lines.
    pub info_desc: Option<text_editor::Content>,
    pub info_more: bool,
    /// Whether the Chat Info Members section shows all of its members, and its search text.
    pub info_all: bool,
    /// Whether the Chat Info Bookmarks show all bookmarks, not only Desktop's 15.
    pub info_bookmarks: bool,
    /// The bookmarked messages that Chat Info fetches.
    hydrating: HashSet<String>,
    /// Whether Chat Info reads the bookmarks room again after a failed restoration.
    restoring_bookmarks: bool,
    /// The Media tab of the expanded Chat Info Media section, or None while it shows only the newest.
    pub info_media: Option<usize>,
    /// Whether the Chat Info avatar shows zoomed to full screen.
    pub info_zoom: bool,
    pub info_query: String,
    /// The Notes of the open chat in the Chat Info panel.
    pub info_note: text_editor::Content,
    /// The poll votes windows with their chats and poll messages.
    pub vote_windows: Vec<(window::Id, String, String)>,
    /// The window that `BEEPER_SCREENSHOT_EXIT` or `BEEPER_SCREENSHOT_SETTINGS` captures after its next frame.
    shot: Option<window::Id>,
    pub login: Login,
    pub verify: verify::Verify,
    pub reauth: reauth::Reauth,
    pub enter_key: enter_key::EnterKey,
    pub cloud: Arc<Cloud>,
    pub avatars: images::Images<Frames>,
    wants: wants::Wants,
    pub media: images::Images<Result<Frames, String>>,
    /// The contact cards of `.vcf` attachments by URL, `None` while they load.
    pub(crate) vcards: HashMap<String, Option<Result<vcard::VCard, String>>>,
    /// The PDFs of the carousel by URL, `None` while they load; their pages are `media` (`pdf.rs`).
    pub(crate) pdfs: HashMap<String, Option<Result<pdf::Doc, String>>>,
    /// The baked gallery tiles (`gallery.rs`).
    tiles: images::Images<image::Handle>,
    /// The frames of the animations cut to their inline box (`gallery.rs`).
    cuts: images::Images<Frames>,
    /// Desktop's account `messages` cache for quotes: a quoted message out of the timeline, `None` while it loads.
    pub(crate) quotes: HashMap<String, Option<Result<Message, String>>>,
    /// Desktop's `dismissError`: the accounts whose disconnected banner was dismissed this session.
    dismissed_errors: HashSet<String>,
    /// The chat that shows Desktop's "Your incognito trial is over" over its composer, while it stays open.
    trial_over_chat: Option<String>,
    /// The accounts whose servers load (Desktop's spinning Refresh List), and when the load started.
    servers_loading: HashMap<String, std::time::Instant>,
    /// Desktop's `StickerPacksPreference`: the installed sticker packs once they load, the parts (room and state key)
    /// that "Use in all chats" turned off, and the pack that Remove removes.
    installed_packs: Option<Vec<InstalledPack>>,
    packs_off: HashSet<(String, String)>,
    pack_removing: Option<String>,
    pub resolving_media: HashMap<String, bool>,
    /// Desktop's `mediaDownloadStore`: the media URLs that a bridge loads only when the user asks (`needsDownload`),
    /// and those whose interactive download runs (`fetching`).
    pub(crate) needs_download: HashSet<String>,
    pub(crate) fetching: HashSet<String>,
    video: Option<video::Video>,
    view_once: view_once::ViewOnce,
    started: std::time::Instant,
    /// Desktop's `animateAvatarsAndEmoji` while the window that `view` draws shows, which `view` reads from the
    /// settings so that the avatars and the custom emoji need no lock of the store.
    animate: std::cell::Cell<bool>,
    /// The main window is minimized, so its animations wait, like Chromium's in a minimized window.
    minimized: bool,
    /// The scale factor of the screen of the windows.
    screen_scale: f32,
    /// The changes of the windows' sizes and places, so that only the last one saves them.
    state_changes: u64,
    /// The debounces of the window state, the members card of the header, the New Chat lookup, the member search of
    /// Add Members, the GIF search, the username check, the close of the emoji picker and the search of the Media window.
    timers: Timers,
}

impl BeeperGuiApp {
    pub fn new(store: SharedStore) -> Self {
        ensure_fonts_loaded();
        let os = OsKind::current();
        let display_server = os.detect_display_server(&std::env::vars().collect());
        let (theme, panel, first_chat, cloud, source) = {
            let st = store.read();
            // Desktop's `InnerApp` shows the home page at start only when the onboarding is done.
            let first = (st.signed_in() && st.beeper_state.stage() == "done").then(|| NOTE_CHAT_ID.to_string());
            let s = &st.settings;
            let cloud = Arc::new(Cloud::of(&st.config));
            let source =
                st.setup.is_none().then(|| current_original_beeper_data_dir(st.config.profile.as_deref())).filter(|d| has_beeper_data(d));
            (s.theme.is_dark(false), false, first, cloud, source)
        };
        let pending = notify::Pending::new(&store.read().chats);
        let st = store.read();
        let demo = beeper_core::matrix::demo_capabilities;
        let resolve = st.bridge_accounts.iter().filter(|_| st.config.demo).map(|b| (b.account_id.clone(), demo()));
        // Desktop's `loadProvisioningCapabilities` gives the Matrix account those of the SDK's `matrix` pseudo-bridge.
        let matrix = ("hungryserv".to_string(), beeper_core::matrix::matrix_capabilities());
        let resolve = resolve.chain([matrix]).collect();
        drop(st);
        // A saved value that does not read or parse, like one edited by hand, gives the default instead of no start.
        let saved = |name: &str| std::fs::read_to_string(store.read().config.data_dir.join(name)).ok();
        let sidebar_width = saved("sidebar-width").and_then(|w| w.trim().parse().ok()).unwrap_or(SIDEBAR_WIDTH);
        let thread_fraction = threads::saved_thread_fraction(&store.read().config.data_dir);
        let filters = chat_list::saved_filters(&store.read().config.data_dir);
        let audio = voice::Player::new(&store.read().config.data_dir);
        let sidebar_hidden = saved("sidebar-hidden").and_then(|h| h.trim().parse().ok()).unwrap_or(false);
        let quit_on_close = store.read().settings.on("quitOnClose");
        let mut app = with_defaults!(Self {
            pane: Pane { size: MAIN_SIZE, ..Pane::default() },
            thread_fraction,
            store,
            os,
            display_server,
            tray_sent: (None, true),
            pal: crate::style::palette(theme, None, 0),
            dark: theme,
            zoom: 1.0,
            text_scale: text_scale(),
            list: chat_list::ListState { filters, ..Default::default() },
            snooze_clock: now_unix_millis(),
            mods: keyboard::Modifiers::empty(),
            booted: beeper_core::config::now_rfc3339_millis(),
            pending,
            cmd_no_reply: true,
            search_partial: true,
            caps: resolve,
            group_encrypted: true,
            audio,
            active_settings_tab: SettingsTab::General,
            storage: StoragePage { ages: [1; 2], kinds: [0b1111, 0b11111], ..Default::default() },
            show_right_panel: panel,
            quit_on_close,
            toast_clock: (String::new(), false, Duration::ZERO),
            online: true,
            sidebar_width,
            sidebar_hidden,
            pin_grid: std::cell::Cell::new((1, 0.0, 0.0)),
            settings_size: SETTINGS_SIZE,
            find_browser: if cfg!(test) { || None } else { beeper_core::browser_login::find_browser },
            info_note: text_editor::Content::new(),
            login: Login::new(source),
            cloud,
            avatars: images::Images::new(64 << 20),
            media: images::Images::new(512 << 20),
            tiles: images::Images::new(64 << 20),
            cuts: images::Images::new(128 << 20),
            started: std::time::Instant::now(),
            animate: std::cell::Cell::new(true),
            screen_scale: 2.0,
        }, default: chat_windows, space_windows, carousel_windows, drawing, drawing_thread, open_threads, thread_area,
            thread_drag, unread_view, unread_menu, hidden, unmapped, opened, unmapped_focus, activation_token,
            system_dark, zoom_drag, maximize_when_placed, seen_requests, dwell, pip, pip_wanted, pip_manual, pip_menu,
            hotkey_query, hotkey_rec, profile, modals, hotkeys_modal, dropping, drop_send, dropped, hotkeys_scrolled, chat_sub,
            reminded, search_room, search_filters, search_select, native_select, cursor, image_clipboard, pressing, forward,
            media_window, in_media, emoji_gen, emoji_hovered, focused, idle, notified, retried, slow_sends, notifications,
            gif_query, gifs, gif_loading, gif_error, gif_next, gif_sel, gif_view, command_palette_query,
            cmd_bar_commands_mode, cmd_submenu, cmd_index, search_index, search_expanded, recent_searches,
            last_archived, creating_chat, new_chats, command_list, memo, pending_dm, link_to, link_sent, link_pick, contact_networks, new_chat_lookup,
            new_chat_search, new_chat_results_expanded, new_chat_account, new_chat_accounts_open, new_chat_query,
            new_chat_expanded, new_chat_chats_expanded, join_matrix_mode, join_room, devices, mics, confirm,
            devices_busy, report_spam, time_edit, recorder, talk, queued, selection,
            select_mode, selection_menu, show_command_palette, settings_query, settings_slider, settings_focus,
            settings_search_on, settings_pick, pref_flash, networks, app_qr, integrations, token_ask, account_page,
            quick_look_target, quick_open, hovered_chat, hover_at, unhovered, flash, typing_shown, typing, status_banner, in_call, muted,
            relaunch_toast, pending_update, key_banner_closed, toast, older_toasts, nudges, confetti, redacted, toast_dismissals, undo_stack, undo_note,
            pill_hover, sticky_banner, mobile_apps_toast, rail_float, sidebar_slide, dragging, rail_hover,
            header_hover, menu_bar, alt_alone, pin_hover, pin_drag, pin_slides, key_sort, user_hover, rail_drag,
            rail_press, main_window, key_targets, swapped, settings_window, login_window, theme_windows,
            labels_windows, label_settings, delete_in, poll_windows, label_window, group_window, blocked_window,
            how_window, nickname_windows, add_accounts, info_desc, info_more, info_all, info_bookmarks, hydrating,
            restoring_bookmarks, info_media, info_zoom, info_query, spaces_window, merge_window, vote_windows, shot,
            verify, reauth, enter_key, wants, vcards, pdfs, quotes, dismissed_errors, trial_over_chat, servers_loading, installed_packs, packs_off, pack_removing, resolving_media, needs_download,
            fetching, video, view_once, minimized, state_changes, last_click, cycling, timers);
        app.store.write().load_recent();
        if let Some(id) = first_chat {
            app.select_chat(&id);
        }
        app.keep_shown();
        app
    }

    /// The pane of the main window and those of the chat windows.
    fn panes(&self) -> impl Iterator<Item = &Pane> {
        std::iter::once(&self.pane).chain(self.chat_windows.iter().map(|w| &w.1))
    }

    pub fn boot(store: SharedStore) -> (Self, Task<UiMessage>) {
        let mut app = Self::new(store);
        // The zoom, which the windows open at.
        app.refresh_theme_and_tray();
        let signed_in = app.pane.selected_chat_id.is_some();
        let mut settings = if signed_in { app.main_window_settings() } else { Self::login_window_settings() };
        let st = app.store.read();
        app.hidden = signed_in && st.settings.on("startMinimized");
        drop(st);
        settings.visible = !app.hidden;
        let (id, open) = match app.hidden && app.unmaps() {
            // Electron maps no window that starts hidden on Wayland, where winit would show it: the main window opens
            // when the app shows.
            true => {
                let id = window::Id::unique();
                app.unmapped.push((id, window::Settings { visible: true, icon: None, ..settings }));
                (id, Task::none())
            }
            false => app.open_window(settings),
        };
        *(if signed_in { &mut app.main_window } else { &mut app.login_window }) = Some(id);
        let open = open.then(move |id| Task::done(id).chain(Self::keep_on_screen(id)));
        let cloud = (signed_in && !app.store.read().config.demo).then(|| app.refresh_cloud_accounts());
        let restore = (signed_in && !app.hidden).then(|| app.restore_subwindows());
        let link = app.store.write().config.link.take();
        let link = link.map(|l| app.open_link(&l));
        let onboard = (!signed_in && app.store.read().signed_in()).then(|| app.resume_onboarding());
        // The silent update check of the testing variant: due when no check ran in this data folder, or the last
        // one is older than a day. The demo never reaches the network, so it does not check.
        let due = !app.store.read().config.demo
            && beeper_core::update::check_due(&beeper_core::update::load_state(&app.store.read().config.data_dir));
        let update = due.then(|| Task::perform(beeper_core::update::check_and_install(false, None), UiMessage::BootUpdateChecked));
        let tasks = [
            open.map(|a0| UiMessage::Window(windows::Msg::Opened(a0))),
            iced::system::theme().map(|a0| UiMessage::Settings(settings::Msg::SystemTheme(a0))),
            app.load_avatars(),
        ];
        (app, Task::batch(tasks.into_iter().chain(cloud).chain(restore).chain(link).chain(onboard).chain(update)))
    }

    /// Starts the loads of the avatars that a view asked for, when a client can load them. The inline avatars of the
    /// demo need none.
    fn load_avatars(&mut self) -> Task<UiMessage> {
        let client = self.store.read().matrix.clone();
        let loadable = |u: &String| client.is_some() || u.starts_with("data:");
        let (urls, rest) = std::mem::take(&mut *self.wants.avatars.borrow_mut()).into_iter().partition(loadable);
        *self.wants.avatars.borrow_mut() = rest;
        let urls: Vec<String> = urls.into_iter().filter(|u| !self.avatars.contains_key(u)).collect();
        self.avatars.extend(urls.iter().map(|u| (u.clone(), None)));
        Task::batch(urls.into_iter().map(|url| {
            let (client, u) = (client.clone(), url.clone());
            Task::perform(
                async move {
                    let _slot = AVATAR_SLOTS.acquire().await.expect("the avatar semaphore stays open");
                    let bytes = match client.filter(|_| !u.starts_with("data:")) {
                        Some(client) => beeper_core::matrix::thumbnail(client, u).await?,
                        None => beeper_core::matrix::media(None, u).await?,
                    };
                    tokio::task::spawn_blocking(move || round_avatar(&bytes)).await.expect("avatar worker thread")
                },
                move |r| UiMessage::Loaded(loads::Msg::Avatar(url, r)),
            )
        }))
    }

    fn face<'a>(&self, url: Option<&str>, name: &str, size: f32, ls: f32) -> El<'a> {
        self.face_alpha(url, name, size, ls, 1.0)
    }

    /// [`Self::face`] at the opacity `alpha`.
    fn face_alpha<'a>(&self, url: Option<&str>, name: &str, size: f32, ls: f32, alpha: f32) -> El<'a> {
        let loaded = url.and_then(|u| self.wants.get(&self.wants.avatars, u, self.avatars.get(u)));
        match loaded {
            // `.redacted .redacted-region img`: `filter: brightness(0)` on a black background.
            Some(_) if crate::style::redacting() => {
                container(Space::new()).width(size).height(size).style(fill_box(Color::BLACK, size / 2.0)).into()
            }
            Some(frames) => self.emoji(frames, move |h| image(h).width(size).height(size).opacity(alpha)),
            None => avatar(name, size, ls, alpha, &self.pal),
        }
    }

    /// The main window shows: it is neither hidden in the tray nor minimized. Chromium draws no frames for a hidden
    /// or minimized window, so the animations of Desktop wait, and those of the app ask for no redraws.
    pub(crate) fn shows(&self) -> bool {
        !self.hidden && !self.minimized
    }

    /// Desktop's `EnhancedImg` of an attachment with "Autoplay GIFs": its animation plays by itself while the window
    /// shows.
    pub(crate) fn autoplays(&self, st: &BeeperStore) -> bool {
        st.settings.on("autoplayGifs") && self.shows()
    }

    /// An avatar or a custom emoji, as Desktop's still image (`rs`, and `EnhancedImg` with `isEmoji`) draws it: it
    /// plays with "Animate avatars and emoji" while the window shows, and shows its first frame otherwise.
    pub(crate) fn emoji<'a>(&self, frames: &Frames, make: impl Fn(image::Handle) -> iced::widget::Image + 'a) -> El<'a> {
        anim::gif(frames, self.animate.get(), self.started, make)
    }

    fn typing_badge<'a>(&self) -> El<'a> {
        let p = &self.pal;
        let dot = |delay| {
            anim::dot(2.0, p.text, self.started, delay, |t| match t {
                ..0.15 => 0.2 + 0.2 * t / 0.15,
                ..0.3 => 0.4 - 0.2 * (t - 0.15) / 0.15,
                _ => 0.2,
            })
        };
        container(row![dot(0), dot(100), dot(200)].spacing(2)).center_y(12).padding([0, 3]).style(fill_box(p.card, 6.0)).into()
    }

    fn chat_avatar<'a>(&self, chat: &Chat, size: f32, ls: f32) -> El<'a> {
        // Desktop's `ThreadAvatar` of a merged chat without a photo: the letter of its title.
        if chat.merge.is_some() {
            return self.face(chat.img_url.as_deref(), &chat.title, size, ls);
        }
        let group = chat.chat_type == "group";
        self.people_avatar(chat.img_url.as_deref(), &chat.title, group, &chat.participants.items, size, ls)
    }

    /// The avatar of a chat with this image and title, or else of its people.
    fn people_avatar<'a>(&self, img: Option<&str>, title: &str, group: bool, users: &[User], size: f32, ls: f32) -> El<'a> {
        fn user(u: &User) -> (Option<&str>, &str) {
            (u.img_url.as_deref(), u.full_name.as_deref().unwrap_or_default())
        }
        let (shown, more) = faces_of(users, group);
        let face = if img.is_some() {
            self.face(img, title, size, ls)
        } else if !group || shown.is_empty() {
            let (url, name) = shown.first().map_or((None, ""), |u| user(u));
            self.face(url, name, size, ls)
        } else {
            const SLOTS: [(f32, f32, f32); 5] =
                [(-0.14, -0.135, 0.48), (0.26, 0.08, 0.35), (-0.06, 0.28, 0.27), (0.25, -0.24, 0.215), (-0.33, 0.2, 0.2)];
            let layers = shown.into_iter().zip(SLOTS).map(|(u, (x, y, k))| {
                let (url, name) = user(u);
                let d = size * k;
                pin(self.face(url, name, d, 0.0)).x(size * (0.5 + x) - d / 2.0).y(size * (0.5 + y) - d / 2.0).into()
            });
            let label = if more > 98 { "99+".to_string() } else { format!("+{more}") };
            let font = size * 0.15 * if more > 9 { 0.85 } else { 1.0 };
            let count = (more > 0).then(|| {
                let t = container(med(label, font).color(self.pal.sub)).center_x(size * 0.3);
                pin(t).x(size * 0.027).y(size * 0.484)
            });
            Stack::with_children(layers).push(count).width(size).height(size).into()
        };
        container(face).style(fill_box(Color { a: 0.1, ..self.pal.strong }, size / 2.0)).into()
    }

    /// Desktop's `ga` (`mainWindowSetSize`): window `id` takes `size`, at most its screen, grows or shrinks around its
    /// center, and stays on the screen. Without a position (Wayland), it only takes the size, the title bar's included.
    pub(crate) fn resize_around(&self, id: window::Id, size: Size) -> Task<UiMessage> {
        let size = Size::new(size.width, size.height - self.title_bar()) * (1.0 / self.zoom);
        let state = window::position(id).then(move |at| window::size(id).map(move |old| (at, old)));
        let state = state.then(move |(at, old)| window::monitor_size(id).map(move |screen| (at, old, screen)));
        state.then(move |(at, old, screen)| {
            let screen = screen.unwrap_or(Size::new(f32::INFINITY, f32::INFINITY));
            let (to, fit) = grown(at.unwrap_or(Point::ORIGIN), old, size, screen);
            let resize = window::resize(id, fit);
            match at {
                Some(_) => Task::batch([resize, window::move_to(id, to)]),
                None => resize,
            }
        })
    }

    /// Desktop's default place of a window that it opens (`openInNewWindow`, `ao.windowFeatures`): 20 px right of and
    /// below the main window.
    pub(crate) fn cascade<T: Send + 'static>(&self, id: window::Id) -> Task<T> {
        let Some(main) = self.main_window else { return Task::none() };
        window::position(main).then(move |at| match at {
            Some(at) => window::move_to(id, at + Vector::new(20.0, 20.0)),
            None => Task::none(),
        })
    }

    /// Desktop's `windowStateKeeper` check of saved bounds (`Yy`, `Ma`): a window more than 50 px off its screen, like
    /// one saved on a screen that is gone, moves onto the screen and shrinks to fit it.
    fn keep_on_screen<T: Send + 'static>(id: window::Id) -> Task<T> {
        const SLACK: f32 = 50.0;
        let state = window::position(id).then(move |at| window::size(id).map(move |size| (at, size)));
        let state = state.then(move |(at, size)| window::monitor_size(id).map(move |screen| (at, size, screen)));
        state.then(move |(at, size, screen)| {
            let (Some(at), Some(screen)) = (at, screen) else { return Task::none() };
            let off =
                at.x < -SLACK || at.y < -SLACK || at.x + size.width > screen.width + SLACK || at.y + size.height > screen.height + SLACK;
            if !off {
                return Task::none();
            }
            let fit = Size::new(size.width.min(screen.width), size.height.min(screen.height));
            let to = Point::new(at.x.clamp(0.0, screen.width - fit.width), at.y.clamp(0.0, screen.height - fit.height));
            Task::batch([window::resize(id, fit), window::move_to(id, to)])
        })
    }

    /// Desktop's `windowStateKeeper("main")`: the main window opens with the bounds and the maximized state of
    /// `window.json`, else centered with the default size.
    fn main_window_settings(&self) -> window::Settings {
        self.saved_window_settings("main", MAIN_SIZE)
    }

    /// Desktop's `windowStateKeeper(key)`: a window opens with its bounds and its maximized state in `window.json`,
    /// else centered with the `size` by default.
    fn saved_window_settings(&self, key: &str, size: Size) -> window::Settings {
        let state = read_window_state(&self.store.read().config.data_dir.join("window.json"));
        let saved = &state["windowState"][key];
        let num = |key: &str| saved[key].as_f64().map(|v| v as f32);
        let size = num("width").zip(num("height")).map_or(size, |(w, h)| Size::new(w, h));
        let at = num("x").zip(num("y")).map(|(x, y)| window::Position::Specific(Point::new(x, y)));
        let maximized = saved["isMaximized"] == true;
        window::Settings { position: at.unwrap_or(window::Position::Centered), maximized, ..Self::window_settings(size) }
    }

    /// Saves the state of the main window to `window.json`.
    fn save_main_window(&self) -> Task<UiMessage> {
        let Some(id) = self.main_window else { return Task::none() };
        self.save_window(id, "main")
    }

    /// Saves the state of window `id` under `key` in `window.json`. A maximized window keeps the bounds from before.
    fn save_window(&self, id: window::Id, key: &'static str) -> Task<UiMessage> {
        let path = self.store.read().config.data_dir.join("window.json");
        // Desktop keeps the bounds in screen pixels with the title bar on Wayland, and iced gives the size of the page
        // in pixels of the zoom.
        let (zoom, bar) = (self.zoom, self.title_bar());
        let size = move |size: Size| Size::new(size.width * zoom, size.height * zoom + bar);
        let state = window::is_maximized(id).then(move |max| window::size(id).map(move |s| (max, size(s))));
        let state = state.then(move |(max, size)| window::position(id).map(move |at| (max, size, at)));
        state.map(move |(max, size, at)| write_window_state(&path, key, max, size, at)).discard()
    }

    /// Desktop's `subwindow-state`: the chat and settings windows to open again at the next launch.
    fn save_subwindows(&self) {
        // Desktop's `zv` keeps no `space-` windows.
        let chats = self.chat_windows.iter().filter(|w| w.1.thread_root.is_none() && !w.1.info);
        let chats = chats.filter(|w| !self.is_space_window(w.0));
        let threads = chats.filter_map(|w| w.1.selected_chat_id.as_deref());
        let threads = threads.map(|t| serde_json::json!({"windowId": format!("thread-{t}"), "type": "thread", "threadId": t}));
        let prefs = self.settings_window.map(|_| serde_json::json!({"windowId": "prefs", "type": "prefs"}));
        let state = serde_json::json!({"openSubwindows": threads.chain(prefs).collect::<Vec<_>>()});
        let path = self.store.read().config.data_dir.join("subwindow-state.json");
        std::fs::write(path, state.to_string()).expect("write the subwindow state");
    }

    /// Opens the windows of the last session, like Desktop's `setupSubwindowRestoreHandler`.
    fn restore_subwindows(&mut self) -> Task<UiMessage> {
        let path = self.store.read().config.data_dir.join("subwindow-state.json");
        let tasks = windows::read_subwindows(&path).into_iter().filter_map(|w| match w {
            windows::Subwindow::Thread(id) => {
                let known = self.store.read().resolve_chat_idx(&id).is_some();
                known.then(|| self.update(UiMessage::Window(windows::Msg::OpenChat(id))))
            }
            windows::Subwindow::Prefs => Some(self.open_settings(self.active_settings_tab)),
        });
        Task::batch(tasks.collect::<Vec<_>>())
    }

    pub fn title(&self, id: window::Id) -> String {
        match () {
            _ if Some(id) == self.settings_window => tr("Settings"),
            // Desktop's `Gyt` title, which it does not translate.
            _ if self.pip.as_ref().is_some_and(|p| p.0 == id) => "Picture in Picture",
            _ if self.theme_windows.iter().any(|w| w.0 == id) => tr("Chat Theme"),
            _ if self.labels_windows.iter().any(|w| w.0 == id) => tr("Edit Labels"),
            _ if self.label_settings.iter().any(|w| w.id == id) => tr("Label Settings"),
            _ if self.poll_windows.iter().any(|w| w.id == id) => tr("New Poll"),
            _ if let Some(d) = self.label_window.as_ref().filter(|d| d.id == id) => match (d.label.is_some(), d.step) {
                (false, _) => tr("New Label"),
                (true, LabelStep::Details) => tr("Edit Label"),
                (true, _) => tr("Chats"),
            },
            _ if self.spaces_window.as_ref().is_some_and(|d| d.id == id) => tr("Edit Spaces"),
            // Desktop's `D3` titles, which it does not translate.
            _ if let Some(d) = self.merge_window.as_ref().filter(|d| d.id == id) => match d.union {
                Some(_) => "Edit merged chat",
                None => "Merge Chats",
            },
            _ if Some(id) == self.blocked_window => tr("Blocked users"),
            // Desktop's `AddAccountsBrowserWindow` title, which it does not translate.
            _ if Some(id) == self.networks.window => "Add an Account",
            _ if Some(id) == self.how_window => tr("How It Works"),
            _ if self.nickname_windows.iter().any(|d| d.id == id) => tr("Account Nickname"),
            _ if let Some(d) = self.group_window.as_ref().filter(|d| d.id == id) => {
                return tr(if d.personal { "Edit Chat for Me" } else { "Edit Group" }).into();
            }
            _ if Some(id) == self.verify.window => "Rusty-Beeper",
            _ if Some(id) == self.reauth.window => tr("Authentication Required"),
            _ if Some(id) == self.enter_key.window => self.enter_key_title(),
            _ if let Some(m) = self.modal_at(id) => m.title(),
            _ if let Some(title) = self.add_account_title(id) => return title,
            _ if let Some((_, _, mid)) = self.vote_windows.iter().find(|w| w.0 == id) => {
                let st = self.store.read();
                let total = st.loaded(mid).and_then(|m| m.poll.as_ref()).map_or(0, PollData::voters);
                return trn("%d vote", "%d votes", total, &[&total]);
            }
            _ if self.media_window.as_ref().is_some_and(|w| w.id == id) => tr("Media"),
            _ if self.carousel_opener(id).is_some() => {
                let pane = &self.chat_windows.iter().find(|w| w.0 == id).expect("an open carousel window").1;
                let st = self.store.read();
                let chat = pane.carousel.as_ref().and_then(|c| st.resolve_chat_idx(&st.loaded(&c.mid)?.chat_id));
                return trf("Media in %s", &[&chat.map_or("Rusty-Beeper".into(), |i| st.chats[i].title.clone())]);
            }
            _ if let Some((.., list)) = self.space_windows.iter().find(|w| w.0 == id) => {
                let title = list.title(&self.store.read());
                return if title.is_empty() { "Rusty-Beeper".into() } else { title };
            }
            _ => match self.chat_windows.iter().find(|w| w.0 == id) {
                Some((_, pane)) => {
                    let st = self.store.read();
                    let chat = pane.selected_chat_id.as_deref().and_then(|c| st.resolve_chat_idx(c));
                    let title = chat.map_or("Rusty-Beeper".into(), |i| st.chats[i].title.clone());
                    // `DCt.title`: the chat's title, else "Chat Info".
                    if pane.blocked_sheet {
                        return chat.map_or_else(|| tr("Chat Info").into(), |i| st.chats[i].title.clone());
                    }
                    return match (pane.info, pane.thread_root.is_some()) {
                        (true, _) => trf("%s — Chat Info", &[&title]),
                        (false, true) => trf("Thread in %s", &[&title]),
                        (false, false) => title,
                    };
                }
                None => {
                    let st = self.store.read();
                    let chat = self.pane.selected_chat_id.as_deref().and_then(|c| st.resolve_chat_idx(c));
                    let title = chat.map(|i| st.chats[i].title.trim()).filter(|t| !t.is_empty());
                    return title.map_or("Rusty-Beeper".into(), |t| format!("Rusty-Beeper | {t}"));
                }
            },
        }
        .into()
    }

    pub fn iced_theme(&self) -> Theme {
        if self.dark {
            Theme::Dark
        } else {
            Theme::Light
        }
    }

    pub fn refresh_theme_and_tray(&mut self) {
        let st = self.store.read();
        self.dark = st.settings.theme.is_dark(self.system_dark);
        self.pal = crate::style::palette(self.dark, st.settings.ui_theme, now_unix_millis());
        // Desktop's Font size sets the root font, which only the sizes in rem follow, and its zoom
        // (`webFrame.setZoomFactor`) scales everything.
        crate::style::set_font_size(st.settings.choice("fontSize").parse().expect("a number option"));
        let zoom = f32::from(st.settings.zoom_percent) / 100.0;
        drop(st);
        if zoom != self.zoom {
            let k = self.zoom / zoom;
            self.zoom = zoom;
            self.rezoom(k);
        }
        self.tray_sent.1 = true;
    }

    /// Splits the visible chats into the pinned tiles and the list rows, in display order.
    fn pins_and_rows<'a>(&self, st: &'a BeeperStore) -> (Vec<&'a Chat>, Vec<&'a Chat>) {
        let (mut pinned, rest): (Vec<&Chat>, Vec<&Chat>) = self
            .visible_chats(st)
            .into_iter()
            // Desktop's `threadsForThreadList`: Reminders, Send Later and Snoozed have no pinned grid.
            .partition(|c| {
                self.list().active_tab.filterable() && self.list().active_tab != InboxTab::Snoozed && c.flags & CHAT_PINNED != 0
            });
        pinned.sort_by_key(|c| (st.pin_rank.get(&c.id).copied().unwrap_or(usize::MAX), c.last_activity.clone()));
        match st.settings.on("regularPinned") {
            true => (vec![], pinned.into_iter().chain(rest).collect()),
            false => (pinned, rest),
        }
    }

    pub fn visible_chats<'a>(&self, st: &'a BeeperStore) -> Vec<&'a Chat> {
        self.chats_with(st, self.list().filters)
    }

    fn list_key(&self, filters: u8) -> ListKey {
        (self.list().active_tab, filters, self.list().selected_account_filter.clone(), self.list().space_view_account.clone())
    }

    /// The chats of the list with `filters`, computed once for each store generation.
    fn chats_with<'a>(&self, st: &'a BeeperStore, filters: u8) -> Vec<&'a Chat> {
        let key = self.list_key(filters);
        let memo = self.memo();
        let known = memo.and_then(|m| m.lists.borrow().get(&key).cloned());
        let order = known.unwrap_or_else(|| {
            let last = self.memo.last.borrow().get(&key).cloned().unwrap_or_else(|| Rc::new([]));
            let order: Rc<[usize]> = self.sorted_chats(st, filters, &last).into();
            if let Some(m) = memo {
                m.lists.borrow_mut().insert(key.clone(), order.clone());
                m.last.borrow_mut().insert(key, order.clone());
            }
            order
        });
        order.iter().map(|&i| &st.chats[i]).collect()
    }

    /// The virtual list keys of the chat rows of the list, made once for each store generation.
    fn row_keys(&self, rest: &[&Chat]) -> Rc<[u64]> {
        let make = || rest.iter().map(|c| vlist::key(&c.id)).collect();
        let Some(memo) = self.memo() else { return make() };
        let key = self.list_key(self.list().filters);
        let keys = memo.keys.borrow_mut().entry(key).or_insert_with(make).clone();
        assert_eq!(keys.len(), rest.len(), "the memo has the keys of the same rows");
        keys
    }

    /// A count of chats, computed once for each store generation.
    fn count(&self, key: &str, count: impl FnOnce() -> usize) -> usize {
        let Some(memo) = self.memo() else { return count() };
        let known = memo.counts.borrow().get(key).copied();
        known.unwrap_or_else(|| {
            let n = count();
            memo.counts.borrow_mut().insert(key.to_string(), n);
            n
        })
    }

    /// The memo, emptied when the store changed after it, or `None` while a write lock can change the store.
    fn memo(&self) -> Option<&Memo> {
        let generation = self.store.generation()?;
        if self.memo.generation.replace(generation) != generation {
            self.memo.lists.borrow_mut().clear();
            self.memo.counts.borrow_mut().clear();
            self.memo.keys.borrow_mut().clear();
            self.memo.by_activity.take();
            self.memo.hits.take();
            self.memo.threads.take();
            self.memo.counted.take();
        }
        Some(&self.memo)
    }

    /// The chat indices of the list with `filters` in list order. The sort starts from `last`, the order of an
    /// older store generation, which it changes little, and its keys end with the chat index, so the order does not
    /// depend on `last`.
    fn sorted_chats(&self, st: &BeeperStore, filters: u8, last: &[usize]) -> Vec<usize> {
        let keep: Vec<bool> = st.chats.iter().map(|c| self.listed(st, filters, c)).collect();
        let mut seen = vec![false; keep.len()];
        let mut list: Vec<usize> =
            (last.iter().copied()).filter(|&i| keep.get(i) == Some(&true) && !std::mem::replace(&mut seen[i], true)).collect();
        list.extend((0..keep.len()).filter(|&i| keep[i] && !seen[i]));
        // Desktop's `nextReminderAtMs`: the sooner of the chat reminder and the earliest message reminder.
        let remind_at = |i: usize| {
            let c = &st.chats[i];
            let chat = c.reminder.as_ref().map(|r| r.remind_at_ms);
            chat.into_iter().chain(self.message_reminder_at(st, c)).min().unwrap_or(0)
        };
        let snoozed = |i: usize| st.chats[i].snoozed_until_ms.unwrap_or(i64::MAX);
        // Desktop's `activityTimestamp`: the newer of the activity and the draft.
        let activity = |i: usize| beeper_core::store::activity_ms(&st.chats[i]);
        // Desktop's `sortTimestamp`, which the reminder orders by message take: the activity without the draft.
        let sort_ms = |i: usize| st.chats[i].last_activity.as_deref().and_then(millis_from_rfc3339).unwrap_or(0);
        // Each key once: the activity parses a timestamp.
        match (self.list().active_tab, st.settings.reminders_order) {
            (InboxTab::Reminders, 0) => list.sort_by_cached_key(|&i| (remind_at(i), i)),
            (InboxTab::Reminders, 1) => list.sort_by_cached_key(|&i| (std::cmp::Reverse(remind_at(i)), i)),
            (InboxTab::Reminders, 2) => list.sort_by_cached_key(|&i| (sort_ms(i), i)),
            (InboxTab::Reminders, _) => list.sort_by_cached_key(|&i| (std::cmp::Reverse(sort_ms(i)), i)),
            (InboxTab::SendLater, _) => list.sort_by_cached_key(|&i| (next_send(st, &st.chats[i].id), i)),
            (InboxTab::Snoozed, _) => list.sort_by_cached_key(|&i| (snoozed(i), i)),
            _ => list.sort_by_cached_key(|&i| (std::cmp::Reverse(activity(i)), i)),
        }
        list
    }

    /// Whether the chat list with `filters` shows `c`.
    fn listed(&self, st: &BeeperStore, filters: u8, c: &Chat) -> bool {
        let on = |i: usize| filters & 1 << i != 0;
        let shown = |i: usize| on(i) || !filter_hit(i, c, st);
        c.listed()
            && self.list().selected_account_filter.as_ref().is_none_or(|a| in_rail_entry(st, a, c))
            // Desktop's `inSpaceViewAccountFilter`: an account takes in the chats of its network spaces too.
            && self.list().space_view_account.as_ref().is_none_or(|a| match network_space(st, a) {
                Some(_) => in_rail_entry(st, a, c),
                None => &c.account_id == a,
            })
            && match self.list().active_tab {
                InboxTab::AllChats => {
                    let hidden = if self.list().selected_account_filter.is_some() { 0 } else { CHAT_HIDDEN };
                    // Desktop's `shouldShowInAllChats`: a snoozed chat leaves the inbox until a message reminder is
                    // due.
                    let snoozed = self.list().selected_account_filter.is_none()
                        && reminders::snoozed_until(st, c).is_some()
                        && !self.due_message_reminder(st, c);
                    c.flags & hidden == 0
                        && !snoozed
                        && shown(F_ARCHIVED)
                        && shown(F_LOW_PRIORITY)
                        && shown(F_REQUESTS)
                }
                InboxTab::Requests => c.flags & CHAT_REQUEST != 0,
                InboxTab::Archived => c.archived_in_list() && shown(F_REQUESTS),
                InboxTab::LowPriority => c.flags & CHAT_LOW_PRIORITY != 0 && shown(F_ARCHIVED) && shown(F_REQUESTS),
                InboxTab::Reminders => c.reminder.is_some() || self.message_reminder_at(st, c).is_some(),
                InboxTab::SendLater => st.scheduled.iter().any(|s| s.chat_id == c.id),
                InboxTab::Snoozed => {
                    reminders::snoozed_until(st, c).is_some()
                        && c.flags & CHAT_HIDDEN == 0
                        && shown(F_ARCHIVED)
                        && shown(F_LOW_PRIORITY)
                        && shown(F_REQUESTS)
                }
            }
            && (!self.list().active_tab.filterable()
                || filters == 0
                || (0..FILTERS.len()).any(|i| on(i) && filter_hit(i, c, st)))
    }

    pub fn select_chat(&mut self, chat_id: &str) {
        // Desktop's `onThreadDeselected` lets a chat that you leave read again.
        self.pane.keep_unread &= self.pane.selected_chat_id.as_deref() == Some(chat_id);
        self.leave_draft();
        // Desktop's `setSelectedThread` gives the keyboard to the composer (`focusMessageInput`), and drops the cursor
        // of the chat list.
        (self.join_matrix_mode, self.pane.key_focus, self.list.cursor) = (false, Default::default(), None);
        if !self.cycling {
            self.push_history(chat_id);
        }
        self.trial_over_chat = self.trial_over_shows(chat_id).then(|| chat_id.to_string());
        // Desktop's timeline mounts new `<img>`s, which load a media that failed again: one that waits for the user to
        // ask for it stays.
        self.media.retain(|_, m| !matches!(m, Some(Err(e)) if !beeper_core::matrix::reload_needed(e)));
        let mut st = self.store.write();
        self.leave_chat(&mut st, Some(chat_id));
        if let Some(old) = self.pane.selected_chat_id.clone() {
            match self.pane.thread.as_ref().and_then(|t| t.thread_root.clone()) {
                Some(root) => drop(self.open_threads.insert(old, root)),
                None => drop(self.open_threads.remove(&old)),
            }
        }
        let idx = st.resolve_chat_idx(chat_id).expect("selected chat exists");
        self.pane.selected_chat_id = Some(chat_id.to_string());
        self.pane.compose_target = None;
        let id = st.chats[idx].id.clone();
        st.load_chat(&id);
        self.pane.unread_divider = message::divider_at(&st, &st.chats[idx], &self.pane_msgs(&st));
        // Desktop reads a chat with an unread divider from there, through the last message in view (`onRangeChange`).
        if !st.incognito() && self.pane.unread_divider.is_none() && !self.pane.keep_unread {
            st.mark_read(idx, false);
        }
        let chat = st.chats[idx].clone();
        self.pane.listed_draft = chat_list::draft_line(&chat);
        let draft = chat.draft.clone().unwrap_or_default();
        self.pane.emoticons.clear();
        let text = composer::stored_text(&mut self.pane, draft.text.as_deref().unwrap_or_default());
        self.pane.composer = composer_with(&text);
        self.pane.attachments = load_draft(&st, &draft).unwrap_or_else(|e| {
            self.status_banner = e;
            Vec::new()
        });
        self.pane.composer_links = draft.discarded_links.into_iter().map(|u| (u, LinkState::Discarded)).collect();
        (self.pane.history, self.pane.draft_due) = (History::default(), false);
        self.pane.timeline.forget_reveal();
        self.pane.scrolled_up = None;
        self.pane.reply_to_message_id = draft.reply_to_message_id;
        (self.pane.editing_message_id, self.pane.stash) = (None, None);
        self.pane.mentions = draft.mentions;
        // Desktop's `seedComposeTarget`: the member chat of the draft's `send_room_id` is the pinned target.
        let members = st.members(idx);
        let seeded = draft.send_room_id.filter(|r| members.iter().any(|&m| st.chats[m].id == *r));
        self.pane.compose_target = seeded.map(|r| (r, true));
        self.pane.selected_msgs.clear();
        self.pane.msg_anchor = None;
        (self.info_desc, self.info_more, self.info_all, self.info_bookmarks) = (None, false, false, false);
        (self.info_media, self.info_zoom) = (None, false);
        self.info_query.clear();
        self.info_note = text_editor::Content::with_text(chat.note.as_deref().unwrap_or_default());
        let pending = st.scheduled.iter().any(|s| s.chat_id == chat.id && !s.canceled);
        let later = draft.send_later.filter(|&(at, _)| at > now_unix_millis());
        (self.pane.send_later, self.pane.sched_fold, self.pane.sched_menu) = (later, (pending, pending), None);
        (self.pane.reply_thread, self.pane.thread, self.pane.thread_menu) = (None, None, None);
        self.unread_view = false;
        // A running load or retry of the last chat goes on to this chat when it ends.
        (self.pane.top.shown, self.pane.top.tries) = (false, 0);
        // Desktop's `maybeCreatePip`: a playing video goes on in Picture in Picture when its chat closes.
        match self.video.as_ref() {
            _ if self.pip.is_some() => {}
            Some(v) if v.playing() && !v.is_full() => self.pip_wanted = true,
            _ => self.video = None,
        }
        drop(st);
        if let Some(root) = self.open_threads.get(chat_id).cloned() {
            self.open_thread(chat_id.into(), root);
        }
        self.mount_merge_prompts();
        self.refresh_theme_and_tray();
    }

    /// Desktop's `isCreatingThread`: a chat that New Chat or Reply Privately asked for is being made. Other toasts
    /// that stay, like a verification request or a download, do not count.
    pub(crate) fn creating_thread(&self) -> bool {
        let busy = [tr("Composing chat..."), tr("Creating group chat...")];
        self.sticky_banner.as_deref().is_some_and(|t| busy.contains(&t))
    }

    /// Desktop's `createThread`: selects the most recent direct chat with the user on the account, or asks the
    /// bridge to make one.
    pub(crate) fn open_dm(&mut self, account: String, user: User, draft: Option<u32>, quote: Option<String>) -> Task<UiMessage> {
        if self.creating_thread() {
            return Task::none();
        }
        // Desktop's `identifierForUser` tries the Matrix ID before the phone number.
        let phone = user.phone_number.as_deref().map(phone_digits).filter(|_| !user.id.starts_with('@'));
        let found = {
            let st = self.store.read();
            let same = |u: &User| match &phone {
                Some(p) => u.phone_number.as_deref().map(phone_digits).as_ref() == Some(p),
                None => u.id == user.id,
            };
            let theirs = |c: &&Chat| c.participants.items.iter().any(|u| u.is_self != Some(true) && same(u));
            let dms = st.chats.iter().filter(|c| c.account_id == account && c.chat_type == "single");
            dms.filter(theirs).max_by(|a, b| a.last_activity.cmp(&b.last_activity)).map(|c| c.id.clone())
        };
        if let Some(id) = found {
            self.new_chats.retain(|d| Some(d.id) != draft);
            self.select_dm(&id, quote);
            return Task::none();
        }
        self.status_banner = tr("Composing chat...").into();
        self.sticky_banner = Some(self.status_banner.clone());
        let bridge = self.bridge(&account);
        let id = match bridge {
            // The demo's chats know the person by the ID.
            beeper_core::matrix::ChatBridge::Matrix(_) | beeper_core::matrix::ChatBridge::Demo(..) => user.id,
            beeper_core::matrix::ChatBridge::Cloud(_) => phone.unwrap_or(user.id),
        };
        let done = move |r| UiMessage::NewChat(new_chat::Msg::DmCreated(draft, account.clone(), quote.clone(), r));
        Task::perform(bridge.create_dm(id), done)
    }

    /// Desktop's `createThread(account.user)`: opens the chat with yourself on the account, or has the bridge make it.
    /// With `link`, Desktop's "Send a link to %s" then sends the install link to it.
    pub(crate) fn message_self(&mut self, account: String, link: bool) -> Task<UiMessage> {
        let st = self.store.read();
        let found = self_chat(&st, &account).map(|c| c.id.clone());
        let b = st.bridge_accounts.iter().find(|b| b.account_id == account);
        let profile = b.and_then(|b| b.remote_profile.clone()).unwrap_or_default();
        let id = b.map(|b| b.login_id.clone()).unwrap_or_default();
        drop(st);
        if link {
            self.link_to = Some((account.clone(), found.clone()));
        }
        if let Some(id) = found {
            self.select_chat(&id);
            self.send_link();
            return Task::none();
        }
        // Desktop's `identifierForUser`: the ID of the user, else the phone number.
        let user = User { id, phone_number: profile.phone, username: profile.username, ..Default::default() };
        self.open_dm(account, user, None, None)
    }

    /// Sends Desktop's install link to the chat with yourself of a "Send a link to %s" once the chat synced, with
    /// "Link sent to %s".
    fn send_link(&mut self) {
        let Some((account, Some(room))) = self.link_to.clone() else { return };
        let mut st = self.store.write();
        if st.resolve_chat_idx(&room).is_none() {
            return;
        }
        self.link_to = None;
        let draft = beeper_core::store::Draft { text: Some(INSTALL_LINK.into()), ..Default::default() };
        let sent = st.send(&room, draft);
        let phone = st.bridge_accounts.iter().find(|b| b.account_id == account).and_then(|b| b.remote_profile.clone());
        let phone = phone.and_then(|p| p.phone).map(|p| fmt_phone(&p)).unwrap_or_default();
        let network = network_name(&account);
        drop(st);
        match sent {
            Ok(_) => {
                self.show(Toast::new(trf("Link sent to %s", &[&phone])));
                self.link_sent = Some((phone, std::time::Instant::now()));
            }
            Err(e) => self.fail(Toast::new(trf("Couldn't send link via %1$s: %2$s", &[&network, &e]))),
        }
    }

    /// Selects a direct chat and puts a quote before its draft, like Desktop's `replyPrivately`.
    fn select_dm(&mut self, chat_id: &str, quote: Option<String>) {
        self.select_chat(chat_id);
        if let Some(q) = quote {
            self.pane.composer = composer_with(&(q + self.pane.composer.text().as_str()));
        }
    }

    /// Desktop's `setPicker` checks: shows a toast when the network of the open chat does not accept the picker. The
    /// sticker picker opens only with "Use sticker packs".
    fn supports(&mut self, kind: Picker) -> bool {
        let st = self.store.read();
        if kind == Picker::Sticker && !st.settings.on("stickerPacks") {
            return false;
        }
        let chat = &st.chats[st.resolve_chat_idx(self.pane().selected_chat_id.as_deref().expect("an open chat")).expect("chat exists")];
        let (ok, toast) = match kind {
            Picker::Gif => (chat.takes(FILE_GIF), "GIFs aren't supported on %s"),
            Picker::Audio => (chat.takes(FILE_VOICE), "Recording audio isn't supported on %s"),
            Picker::Sticker => (chat.takes(FILE_STICKER), "Stickers aren't supported on %s"),
        };
        let net = network_name(&chat.account_id);
        drop(st);
        if !ok {
            self.status_banner = trf(toast, &[&net]);
        }
        ok
    }

    /// The selected message when only one message is selected.
    fn single_msg(&self) -> Option<&String> {
        Some(&self.pane().selected_msgs).filter(|s| s.len() == 1).map(|s| &s[0])
    }

    fn selected_message(&self) -> Option<Message> {
        let st = self.store.read();
        self.single_msg().map(|id| st.message(id).clone())
    }

    /// Desktop's `downloadSelectedMessageAttachments`: the attachments of every selected message but view-once media,
    /// in the order of the timeline.
    fn download_selected(&self, st: &BeeperStore) -> Option<UiMessage> {
        let msgs = self.timeline(st).0.into_iter().filter(|m| self.pane().selected_msgs.contains(&m.id));
        let files: Vec<UiMessage> = msgs
            .filter(|m| !m.attachments.is_empty() && !m.view_once())
            .map(|m| UiMessage::Message(message::Msg::Download(m.id.clone(), None)))
            .collect();
        (!files.is_empty()).then_some(UiMessage::Commands(files))
    }

    /// The messages of the open chat in timeline order, and which of them Desktop lets you select.
    fn timeline<'a>(&self, st: &'a BeeperStore) -> (Vec<&'a Message>, Vec<bool>) {
        let msgs = self.pane_msgs(st);
        let members = st.settings.on("membershipEvents");
        let live = msgs.iter().map(|m| m.is_deleted != Some(true) && (members || !membership(m))).collect();
        (msgs, live)
    }

    /// The messages of the pane: Desktop's `messageListData` of the chat without the replies only in threads, or
    /// Desktop's `getReplyThreadListData` of the thread of the pane: its root and its replies.
    fn pane_msgs<'a>(&self, st: &'a BeeperStore) -> Vec<&'a Message> {
        let cid = self.pane().selected_chat_id.as_deref().expect("an open chat");
        if let Some(root) = &self.pane().thread_root {
            let root_msg = st.loaded(root);
            return root_msg.into_iter().chain(st.thread_replies(root)).collect();
        }
        let cid = &st.chats[st.resolve_chat_idx(cid).expect("an open chat")].id;
        // A merged chat shows the replies of a member chat as that chat does.
        let all = st.chat_timeline(cid).into_iter();
        all.filter(|m| !m.thread_only(st.threaded(st.chat(&m.chat_id)))).collect()
    }

    /// The arrow keys select messages when no panel is open and the composer is empty.
    pub(crate) fn quick_react(&self, mid: String) -> UiMessage {
        let chat = self.pane().selected_chat_id.clone().expect("an open chat");
        let st = self.store.read();
        // Desktop's `REACT_WITH`: only a reaction that the network takes.
        match crate::emoji::allowed_reaction(&st.chat(&chat).allowed_reactions, &st.settings.quick_reaction) {
            Some(key) => UiMessage::Message(message::Msg::ToggleReaction(chat, mid, key)),
            None => UiMessage::Noop,
        }
    }

    /// The width of the rail and the chat list. Desktop keeps it when the space bar hides.
    fn left_width(&self) -> f32 {
        if !self.sidebar_shown() {
            0.0
        } else {
            68.0 + self.sidebar_width
        }
    }

    /// The room of the open chat and Chat Info in the main window (Desktop's `.subheader-content`): the window less
    /// the sidebar, or the 8 px frame where it hides, the 8 px frame on the right, and the 8 px gap between the two.
    fn chat_room(&self) -> f32 {
        let left = if self.sidebar_shown() { self.left_width() } else { 8.0 };
        self.pane.size.width - left - 8.0 - 8.0
    }

    /// The width of Desktop's `.thread-info` beside the chat: it shares the room with the chat (`flex: 1` both),
    /// up to its `max-width: 300px`, so a narrow window gives each half of it.
    pub(crate) fn info_width(&self) -> f32 {
        (self.chat_room() / 2.0).clamp(0.0, 300.0)
    }

    /// The width of Desktop's `.conversation` of the pane that `view` draws: in the main window, the room less Chat
    /// Info while it shows; in a chat window or beside a thread, the window less its 8 px frame; in a thread pane, its
    /// width.
    pub(crate) fn conversation_width(&self) -> f32 {
        if self.drawing_thread.get() {
            return self.thread_width();
        }
        let main = self.drawing.get().is_none() && !self.drawing_thread.get();
        if !main || self.pane.thread.is_some() || !self.selection.is_empty() {
            return self.pane().size.width - 16.0;
        }
        match self.show_right_panel {
            true => self.chat_room() - self.info_width(),
            false => self.chat_room() + 8.0,
        }
    }

    /// The width of the chat list: Desktop's `threads` width, which takes the space of a hidden space bar.
    fn list_width(&self, st: &BeeperStore) -> f32 {
        self.sidebar_width + if st.settings.on("showSidebar") && !self.list().locked { 0.0 } else { 68.0 }
    }

    /// The chat list shows in the drawn window: Desktop opens a space window with its sidebar shown.
    fn sidebar_shown(&self) -> bool {
        !self.sidebar_hidden || self.list().locked
    }

    /// Desktop's `canStartEditMessage` and `canEditMessage` of `m`.
    fn can_edit(&self, m: &Message) -> bool {
        let st = self.store.read();
        let chat = st.chat(&m.chat_id);
        editable(m, chat) && edit_open(m, chat.messages)
    }

    /// The newest message you can edit in the open chat.
    fn last_own_message(&self) -> Option<Message> {
        let st = self.store.read();
        let id = self.pane().selected_chat_id.as_deref().expect("an open chat");
        let chat = st.chat(id);
        let own = st.timeline_indices(id).iter().map(|&i| &st.messages[i]).rfind(|m| editable(m, chat) && edit_open(m, chat.messages));
        own.cloned()
    }

    fn can_select_messages(&self) -> bool {
        self.pane().selected_chat_id.is_some()
            && self.creating_chat.is_none()
            && !self.show_command_palette
            && self.forward.is_none()
            && self.pane().emoji.is_none()
            && (!self.pane().selected_msgs.is_empty() || self.pane().composer.is_empty())
    }

    /// Leave the selected chat for `next`: save its draft, and drop its elapsed reminder (`onNavigateAwayFrom`).
    /// Like Desktop's `onThreadDeselected`, leaving does not read the chat: what came in while you were not there,
    /// or below the view, stays unread.
    fn leave_chat(&self, st: &mut BeeperStore, next: Option<&str>) {
        let Some(prev) = self.pane().selected_chat_id.as_deref().filter(|&p| Some(p) != next) else { return };
        save_draft(st, self.pane());
        st.leave_draft(prev);
        let idx = st.resolve_chat_idx(prev).expect("selected chat exists");
        if self.expired(&st.chats[idx]) {
            st.set_reminder(idx, None);
        }
    }

    /// Quits the app; the open chats keep their drafts.
    fn quit(&mut self) -> Task<UiMessage> {
        self.save_drafts();
        self.save_subwindows();
        self.save_main_window().chain(iced::exit())
    }

    /// Desktop's `TopOfThread` effect: loads older messages of the open chat while the top of its timeline is on
    /// screen, up to 5 loads that bring no message.
    fn load_older(&mut self) -> Task<UiMessage> {
        let top = &self.pane.top;
        if !top.shown || top.loading.is_some() || top.waiting || top.tries >= 5 {
            return Task::none();
        }
        let st = self.store.read();
        let Some(chat) = self.pane.selected_chat_id.as_deref().and_then(|c| st.resolve_chat_idx(c)) else {
            return Task::none();
        };
        let chat = &st.chats[chat];
        if !has_older(&st, chat) {
            return Task::none();
        }
        let (id, before) = (chat.id.clone(), st.chat_timeline(&chat.id).len());
        drop(st);
        self.pane.top.loading = Some((std::time::Instant::now(), id.clone(), before));
        let load = beeper_core::matrix::load_older(self.store.clone(), id);
        Task::perform(load, |a0| UiMessage::Timeline(timeline::Msg::LoadedOlder(a0)))
    }

    /// Desktop's `refreshMessages`: it runs as a load of older messages, so that none runs with it and the top of the
    /// timeline loads older messages again after it.
    fn refresh_chat(&mut self, chat: String) -> Task<UiMessage> {
        if self.pane.top.loading.is_some() {
            return Task::none();
        }
        let before = self.store.read().chat_timeline(&chat).len();
        (self.pane.top.loading, self.pane.top.tries) = (Some((std::time::Instant::now(), chat.clone(), before)), 0);
        let refresh = beeper_core::matrix::refresh_chat(self.store.clone(), chat);
        Task::perform(refresh, |r| UiMessage::Timeline(timeline::Msg::Refreshed(r)))
    }

    /// Desktop's `TopOfThread` loads again when the chat gets older messages while its top is on screen, as when the
    /// first sync of a joined room brings a page: in the main pane and in each chat window.
    fn load_older_everywhere(&mut self) -> Task<UiMessage> {
        let mut tasks = vec![self.load_older()];
        for id in self.chat_windows.iter().map(|w| w.0).collect::<Vec<_>>() {
            self.swap_window(id);
            let task = self.load_older();
            self.swap_window(id);
            tasks.push(task.map(move |m| UiMessage::InWindow(id, Box::new(m))));
        }
        Task::batch(tasks)
    }

    /// The end of a load of older messages. A retry follows with Desktop's backoff: 100 ms * 2^tries up to 3 s, with
    /// the tries reset when messages came.
    fn loaded_older(&mut self, r: Result<(), String>) -> Task<UiMessage> {
        let (_, chat, before) = self.pane.top.loading.take().expect("a load ran");
        let st = self.store.read();
        let open = self.pane.selected_chat_id.as_deref().and_then(|c| st.resolve_canonical_chat_id(c));
        let count = open.as_ref().map(|c| st.chat_timeline(c).len());
        drop(st);
        if open != Some(chat) {
            return self.load_older();
        }
        if let Err(e) = r {
            // The next time the top comes on screen, it tries again.
            self.fail(Toast::new(format!("Could not load older messages: {e}")));
            return Task::none();
        }
        let top = &mut self.pane.top;
        (top.tries, top.waiting) = (if count == Some(before) { top.tries + 1 } else { 0 }, true);
        let wait = Duration::from_millis((100 * 2u64.pow(top.tries)).min(3000));
        Task::perform(async move { tokio::time::sleep(wait).await }, |()| UiMessage::Timeline(timeline::Msg::LoadOlder))
    }

    /// How far the sidebar's slide is, `transition: all 0.2s cubic-bezier(0.165, 0.84, 0.44, 1)`, while it runs.
    pub(crate) fn sidebar_progress(&self) -> Option<f32> {
        let t = self.sidebar_slide?.elapsed().as_secs_f32() / 0.2;
        (t < 1.0).then(|| crate::style::cubic_bezier(t, [0.165, 0.84, 0.44, 1.0]))
    }

    fn set_sidebar_hidden(&mut self, hidden: bool) {
        if self.sidebar_hidden != hidden {
            self.sidebar_hidden = hidden;
            self.sidebar_slide = Some(std::time::Instant::now());
            let path = self.store.read().config.data_dir.join("sidebar-hidden");
            std::fs::write(path, hidden.to_string()).expect("write sidebar-hidden");
        }
    }

    /// Desktop's `pushThreadHistory`, which the command bar, the History menu and the next launch show.
    fn push_history(&mut self, chat_id: &str) {
        self.store.write().push_recent_chat(chat_id);
    }

    /// Selects the chat `by` steps older in the history, or the most recent chat when no chat is open.
    fn step_history(&mut self, by: isize) -> Task<UiMessage> {
        let st = self.store.read();
        let list: Vec<&String> = st.recent_chat_ids.iter().filter(|c| st.resolve_chat_idx(c).is_some()).collect();
        let at = self.pane.selected_chat_id.as_ref().map(|s| list.iter().position(|c| *c == s));
        let to = if let Some(at) = at { (at.map_or(-1, |a| a as isize) + by).rem_euclid(list.len().max(1) as isize) as usize } else { 0 };
        let Some(id) = list.get(to).map(|c| c.to_string()) else { return Task::none() };
        drop(st);
        let cycling = std::mem::replace(&mut self.cycling, true);
        let task = self.update(UiMessage::SelectChat(id));
        self.cycling = cycling;
        task
    }

    pub fn step_chat(&mut self, delta: isize) {
        let next = self.chat_by(&self.store.read(), delta).map(|c| c.id.clone());
        if let Some(next) = next {
            self.select_chat(&next);
        }
    }

    /// The chat list of the space window that `view` draws, else that of the main window; in `update`, the list of
    /// the window that sent the message.
    fn list(&self) -> &chat_list::ListState {
        let drawn = self.drawing.get().and_then(|id| self.space_windows.iter().find(|w| w.0 == id));
        drawn.map_or(&self.list, |w| &w.2)
    }

    /// The pane of the window that `view` draws; in `update`, the pane of the window that sent the message.
    fn pane(&self) -> &Pane {
        let pane = match self.drawing.get() {
            Some(id) => &self.chat_windows.iter().find(|w| w.0 == id).expect("a drawn chat window").1,
            None => &self.pane,
        };
        match self.drawing_thread.get() {
            true => pane.thread.as_deref().expect("a drawn thread pane"),
            false => pane,
        }
    }

    pub fn update(&mut self, msg: UiMessage) -> Task<UiMessage> {
        let (shown, dismissals, stacked) = (self.stackable_toast(), self.toast_dismissals, self.older_toasts.len());
        // The windows that `handle` swaps in follow their own chat lists there.
        let pointed = self.swapped.is_none().then(|| self.pointed());
        let task = self.handle(msg);
        self.link_drafts();
        let reveal = pointed.map_or_else(Task::none, |p| self.reveal_pointed(p));
        self.dwell();
        let task = Task::batch([task, reveal, self.view_requests(), self.pip()]);
        self.keep_shown();
        // A toast with the same text replaces the shown one, unless Desktop's toast ID tells them apart, and so does
        // one with the same ID, like Desktop's `addToast` with the ID of a toast.
        let replaced = |t: &(Toast, Duration)| {
            let id = self.toast.as_ref().filter(|n| n.text == self.status_banner).and_then(|n| n.id.as_ref());
            let same = id.is_some() && t.0.id.as_ref() == id;
            !self.status_banner.is_empty() && !same && (t.0.text != self.status_banner || t.0.id.as_ref() != id)
        };
        if let Some(t) = shown.filter(|t| dismissals == self.toast_dismissals && replaced(t)) {
            // A toast that stays keeps its place in the stack, under the new one.
            if t.0.stays && self.sticky_banner.as_ref() == Some(&t.0.text) && self.status_banner != t.0.text {
                self.sticky_banner = None;
            }
            // It is older than the toasts that this message stacked.
            self.older_toasts.insert(stacked.min(self.older_toasts.len()), t);
            self.trim_older_toasts();
        }
        if self.status_banner.is_empty() && self.older_toasts.is_empty() {
            self.toast_clock.1 = false;
        }
        if !std::mem::take(&mut self.tray_sent.1) {
            return task;
        }
        // Desktop's tray menu offers Show Window while the window hides or is minimized.
        let now = (self.badge_count(), self.shows());
        if self.tray_sent.0.replace(now) == Some(now) {
            return task;
        }
        Task::batch([task, badge_sync(now.0, now.1)])
    }

    /// Tells the drafts sync which chats are open and whether their composers take a synced draft, and shows the
    /// synced drafts that replaced the drafts of open chats.
    fn link_drafts(&mut self) {
        use beeper_core::drafts::Composer;
        let st = self.store.read();
        let link = st.drafts.link.clone();
        let mut open = HashMap::new();
        for (i, p) in self.panes().enumerate() {
            let Some(idx) = p.selected_chat_id.as_deref().and_then(|c| st.resolve_chat_idx(c)) else { continue };
            // The recorder belongs to the composer of the main window.
            let unsyncable = p.editing_message_id.is_some() || (i == 0 && self.recorder.is_some());
            let accepts = !unsyncable && p.attachments.is_empty() && !p.draft_due;
            open.insert(st.chats[idx].id.clone(), Composer { accepts, unsyncable });
        }
        let applied = {
            let mut l = link.lock().unwrap();
            if l.open != open {
                l.open = open;
            }
            std::mem::take(&mut l.applied)
        };
        for chat in applied {
            composer::show_synced_draft(&st, &mut self.pane, &chat);
            for w in &mut self.chat_windows {
                composer::show_synced_draft(&st, &mut w.1, &chat);
            }
        }
    }

    /// Desktop's `updateAppBadgeCount`: the unread chats in all chats or in the chat list, by "Badge count".
    /// The open chat shows a composer: it is available, not upgraded, not blocked, and the user did not leave it.
    fn can_compose(&self) -> bool {
        let st = self.store.read();
        let chat = self.pane.selected_chat_id.as_deref().and_then(|c| st.resolve_chat_idx(c)).map(|i| &st.chats[i]);
        chat.is_some_and(|c| unavailable(&st, c).is_none() && c.replacement_room.is_none() && !st.user_blocked(c) && !c.exited())
    }

    fn badge_count(&self) -> u32 {
        let st = self.store.read();
        // Desktop's `updateAppBadgeCount` shows nothing while signed out.
        if !st.signed_in() {
            return 0;
        }
        let counts = |c: &Chat| {
            c.flags & (CHAT_HIDDEN | CHAT_ARCHIVED | CHAT_REQUEST) == 0
                && c.flags & CHAT_UNREAD != 0
                && (c.unread_mentions > 0 || !st.notifications_muted(c))
        };
        // The count is kept until the store or the list changes, because each update of a sync sends it.
        let n = match st.settings.pref("badgeCount") {
            0 => return 0,
            1 => self.count("badge", || st.chats.iter().filter(|c| counts(c)).count()),
            _ => self.count(&format!("badge {:?}", self.list_key(self.list().filters)), || {
                self.visible_chats(&st).into_iter().filter(|c| counts(c)).count()
            }),
        };
        // Desktop counts one more with unread threads.
        let n = n + usize::from(!self.unread_threads(&st, false).is_empty());
        u32::try_from(n).unwrap_or(u32::MAX)
    }

    fn handle(&mut self, msg: UiMessage) -> Task<UiMessage> {
        // Another key while Alt is down keeps the release of Alt from toggling the menu bar.
        if let UiMessage::WindowKey(_, key, _) = &msg {
            self.alt_alone &= *key == Key::Named(Named::Alt);
        }
        // Desktop's `persistDraftRecord` after a change of the attachments, the quote, Send Later or the link previews.
        self.pane.draft_due |= matches!(
            msg,
            UiMessage::Composer(composer::Msg::FilesLoaded(_))
                | UiMessage::Composer(composer::Msg::Pasted(_))
                | UiMessage::Composer(composer::Msg::DiscardAttachment(_))
                | UiMessage::Gifs(gifs::Msg::Downloaded(..))
                | UiMessage::Gifs(gifs::Msg::StickerLoaded(..))
                | UiMessage::Composer(composer::Msg::StartReply(_))
                | UiMessage::Composer(composer::Msg::CancelMode)
                | UiMessage::Scheduled(scheduled::Msg::Set(_))
                | UiMessage::Composer(composer::Msg::RemoveLinkPreview(_))
        );
        self.pane.thread_focus &= !activates(&msg);
        // A click in the chat, or a key that types into the composer, takes the keyboard from the composer's buttons.
        if activates(&msg) || matches!(msg, UiMessage::Composer(composer::Msg::Type(_))) {
            self.pane.key_focus.set(None);
        }
        match msg {
            // Each domain handles its own messages in its module.
            UiMessage::Accounts(msg) => return self.accounts(msg),
            UiMessage::Networks(msg) => return self.networks(msg),
            UiMessage::Blocking(msg) => return self.blocking(msg),
            UiMessage::Nudge(msg) => return self.nudge(msg),
            UiMessage::Merged(msg) => return self.merged(msg),
            UiMessage::MergeSuggest(msg) => return self.merge_suggest(msg),
            UiMessage::Nickname(msg) => return self.nickname(msg),
            UiMessage::Focus(msg) => return self.key_focus(msg),
            UiMessage::ChatList(msg) => return self.chat_list(msg),
            UiMessage::ChatTheme(msg) => return self.chat_theme(msg),
            UiMessage::CommandBar(msg) => return self.command_bar(msg),
            UiMessage::Composer(msg) => return self.composer(msg),
            UiMessage::Forward(msg) => return self.forward(msg),
            UiMessage::Gallery(msg) => return self.gallery(msg),
            UiMessage::Gifs(msg) => return self.gifs(msg),
            UiMessage::Hotkeys(msg) => return self.hotkeys(msg),
            UiMessage::Info(msg) => return self.info(msg),
            UiMessage::Select(msg) => return self.select(msg),
            UiMessage::Integrations(msg) => return self.integrations(msg),
            UiMessage::Labels(msg) => return self.labels(msg),
            UiMessage::Loaded(msg) => return self.loaded(msg),
            UiMessage::Media(msg) => return self.media_view(msg),
            UiMessage::Members(msg) => return self.members(msg),
            UiMessage::MenuBar(msg) => return self.menu_bar(msg),
            UiMessage::Message(msg) => return self.message(msg),
            UiMessage::NewChat(msg) => return self.new_chat(msg),
            UiMessage::Notify(msg) => return self.notify_event(msg),
            UiMessage::Pins(msg) => return self.pins(msg),
            UiMessage::Sort(msg) => return self.sortable(msg),
            UiMessage::Rail(msg) => return self.rail(msg),
            UiMessage::Record(msg) => return self.record(msg),
            UiMessage::Call(msg) => return self.call(msg),
            UiMessage::Reminders(msg) => return self.reminders(msg),
            UiMessage::TimeSuggestions(msg) => return self.time_suggestions(msg),
            UiMessage::Scheduled(msg) => return self.scheduled(msg),
            UiMessage::Settings(msg) => return self.settings(msg),
            UiMessage::Thread(msg) => return self.threads(msg),
            UiMessage::Timeline(msg) => return self.timeline_scroll(msg),
            UiMessage::Idle(msg) => return self.idle(msg),
            UiMessage::Toast(msg) => return self.toasts(msg),
            UiMessage::UserCard(msg) => return self.user_card(msg),
            UiMessage::Video(msg) => return self.video(msg),
            UiMessage::ViewOnce(msg) => return self.view_once(msg),
            UiMessage::Voice(msg) => return self.voice(msg),
            UiMessage::Window(msg) => return self.windows(msg),
            UiMessage::Zoom(msg) => return self.set_zoom(msg),
            UiMessage::SelectChat(_) if self.recorder.is_some() => self.status_banner = tr("Stop recording to switch chats").into(),
            // Desktop's composer `autofocus = "end"` when a chat opens.
            UiMessage::SelectChat(id) => {
                self.select_chat(&id);
                let (previews, unread) = (self.fetch_link_previews(), self.scroll_to_unread());
                let bookmarks = self.retry_bookmarks();
                return Task::batch([previews, bookmarks, self.close_notifications(), operation::focus("composer-input"), unread]);
            }
            UiMessage::SwitchCard => {
                self.list.chat_menu = Some((SWITCH_CARD.into(), self.cursor.get()));
                // Desktop's merged chat `composeSwitchTargets.onOpen` dismisses the switcher nudge.
                if self.merged_targets(&self.store.read()).is_some_and(|t| t.len() >= 2) {
                    self.dismiss_nudge();
                }
            }
            UiMessage::SwitchChat(id) if self.merged_targets(&self.store.read()).is_some() => {
                // Desktop's merged chat `composeSwitchTargets.onSelect`: `setComposeTarget`, which saves the draft.
                self.list.chat_menu = None;
                self.pane.compose_target = Some((id, true));
                self.pane.draft_due = true;
            }
            UiMessage::SwitchChat(id) => self.switch_chat(id),
            UiMessage::InThread(msg) => return self.in_thread(*msg),
            UiMessage::TypingTick => {
                let client = self.store.read().matrix.clone();
                let ended: Vec<String> = self.typing.extract_if(|_, at| at.elapsed() >= TYPING_STOP).map(|(chat, _)| chat).collect();
                let notices = ended.into_iter().filter_map(|chat| {
                    let stop = beeper_core::matrix::typing(client.clone()?, chat, false);
                    Some(Task::future(stop).discard())
                });
                return Task::batch(notices);
            }
            UiMessage::SaveDrafts => self.save_drafts(),
            msg @ (UiMessage::OpenPollCreator(..)
            | UiMessage::Poll(..)
            | UiMessage::OpenEditSpaces
            | UiMessage::Spaces(..)
            | UiMessage::OpenEditGroup(..)
            | UiMessage::OpenEditForMe(..)
            | UiMessage::Group(..)
            | UiMessage::Profile(..)
            | UiMessage::UndoAction) => return self.handle_editors(msg),
            msg @ (UiMessage::Modifiers(..)
            | UiMessage::InputEscape(..)
            | UiMessage::WindowText(..)
            | UiMessage::WindowKey(..)
            | UiMessage::Commands(..)
            | UiMessage::RunHotkey(..)
            | UiMessage::Ask(..)
            | UiMessage::Logout
            | UiMessage::LoggedOut(..)) => return self.handle_keys(msg),
            // Desktop's "Close Chat Info" of a detached Chat Info closes its window.
            UiMessage::ToggleRightPanel if self.pane.info => return self.close_window(self.swapped.expect("a window")),
            UiMessage::ToggleRightPanel => {
                // Desktop shows Chat Info or the thread pane, not both.
                let closed = self.pane.thread.take().is_some();
                self.show_right_panel = closed || !self.show_right_panel;
                let retry = self.retry_bookmarks();
                return Task::batch([retry, self.settle()]);
            }
            UiMessage::Capabilities(account, r) => match r {
                Ok(v) => drop(self.caps.insert(account, v)),
                Err(e) => eprintln!("provisioning capabilities failed: {e}"),
            },
            UiMessage::QuickEmoji(Some(slot)) => {
                let open = self.open_emoji(None);
                self.pane.emoji.as_mut().expect("the picker is open").pref = Some(slot);
                return open;
            }
            UiMessage::QuickEmoji(None) => self.pane.emoji = None,
            UiMessage::Emoji(m) => return self.update_emoji(m),
            msg @ (UiMessage::Upserted(..)
            | UiMessage::ChatUpserted(..)
            | UiMessage::Typing(..)
            | UiMessage::AnimationTick
            | UiMessage::Pushed(..)
            | UiMessage::DismissRecoveryReminder
            | UiMessage::DismissTrialOver) => return self.handle_sync(msg),
            UiMessage::OpenModal(m, from) => return self.open_modal(m, from),
            UiMessage::OpenQuickLook(title, detail) => self.quick_look_target = Some((title, detail)),
            UiMessage::CloseModals => return self.close_modals(),
            UiMessage::Noop => {}
            UiMessage::Relist => {
                // Above its bottom, the timeline reads through its last row in view; at the bottom its sensor reads.
                if self.pane.scrolled_up.is_some_and(|(up, _)| up) {
                    self.read_open_chat();
                }
                return Task::none();
            }
            UiMessage::LoadWanted => return Task::batch([self.load_avatars(), self.load_media(), self.load_quotes()]),
            msg @ (UiMessage::OpenUrl(..) | UiMessage::Opened(..) | UiMessage::ShowInFolder(..)) => return self.handle_links(msg),
            UiMessage::Confetti => self.confetti = Some(confetti::Confetti::fire(self.pane.size)),
            UiMessage::ToggleRedacted => self.redacted ^= true,
            UiMessage::CheckUpdates => return self.check_for_updates(false),
            UiMessage::InstallUpdate => return self.check_for_updates(true),
            UiMessage::UpdateChecked(result) => {
                self.remember_check();
                match result {
                    Ok(beeper_core::update::UpdateOutcome::UpToDate(v)) => {
                        self.show(Toast::new(trf("You have the latest testing release: %s", &[&v])))
                    }
                    Ok(beeper_core::update::UpdateOutcome::Available(check)) => self.offer_update(check),
                    Ok(beeper_core::update::UpdateOutcome::Applied(_)) => {}
                    Err(e) => self.fail(Toast::new(format!("Could not check for updates: {e}"))),
                }
            }
            UiMessage::BootUpdateChecked(result) => {
                self.remember_check();
                // A silent check shows only a newer release the user has not skipped, and never an error.
                if let Ok(beeper_core::update::UpdateOutcome::Available(check)) = result {
                    let dir = self.store.read().config.data_dir.clone();
                    let dismissed = beeper_core::update::load_state(&dir).dismissed.as_deref() == Some(check.tag.as_str());
                    if !dismissed {
                        self.offer_update(check);
                    }
                }
            }
            UiMessage::UpdateInstalled(result) => match result {
                Ok(beeper_core::update::UpdateOutcome::Applied(_)) => {
                    self.pending_update = None;
                    restart();
                }
                Ok(_) => self.show(Toast::new(tr("No newer release to install").into())),
                Err(e) => self.fail(Toast::new(format!("Could not install the update: {e}"))),
            },
            UiMessage::SkipUpdate => {
                if let Some(tag) = self.pending_update.as_ref().map(|c| c.tag.clone()) {
                    let dir = self.store.read().config.data_dir.clone();
                    let mut state = beeper_core::update::load_state(&dir);
                    state.dismissed = Some(tag.clone());
                    match beeper_core::update::save_state(&dir, &state) {
                        Ok(()) => {
                            self.pending_update = None;
                            self.show(Toast::new(format!("Will not offer {tag} again")));
                        }
                        Err(e) => self.fail(Toast::new(format!("Could not skip the release: {e}"))),
                    }
                }
                return Task::none();
            }
            UiMessage::ToggleIncognito => {
                let on = !self.store.read().settings.on("incognito");
                let task = self.update(UiMessage::Settings(settings::Msg::SetPref("incognito", u8::from(on))));
                let typing = self.store.read().settings.on("typingIndicators");
                let (text, action) = match (on, typing) {
                    (true, true) => ("Incognito mode on. Also hide when you're typing from recipients?", "Hide typing"),
                    (false, false) => ("Incognito mode off. Also show when you're typing to recipients?", "Show typing"),
                    (true, false) => ("Incognito mode on.", ""),
                    (false, true) => ("Incognito mode off.", ""),
                };
                let undo = (tr("Undo"), UiMessage::UndoAction);
                let typing = UiMessage::Commands(vec![
                    UiMessage::Toast(toasts::Msg::DismissBanner),
                    UiMessage::Settings(settings::Msg::SetPref("typingIndicators", u8::from(!typing))),
                ]);
                let (buttons, right) = if action.is_empty() { (Vec::new(), Some(undo)) } else { (vec![(tr(action), typing), undo], None) };
                self.show(Toast { buttons, right, ..Toast::new(tr(text).into()) });
                return task;
            }
            UiMessage::HeaderHover(on) => {
                let h = &mut self.header_hover;
                h.1 += 1;
                if on {
                    h.0 = true;
                    self.timers.header.cancel();
                } else {
                    let end = UiMessage::HeaderHoverEnd(h.1);
                    return self.timers.header.after(Duration::from_millis(500), end);
                }
            }
            UiMessage::HeaderHoverEnd(n) if n == self.header_hover.1 => self.header_hover.0 = false,
            UiMessage::HeaderHoverEnd(_) => {}
            UiMessage::InWindow(id, msg) if self.media_window.as_ref().is_some_and(|w| w.id == id) => {
                let task = self.as_media(|s| s.handle(*msg));
                return task.map(move |m| UiMessage::InWindow(id, Box::new(m)));
            }
            UiMessage::InWindow(id, msg) => {
                if self.chat_windows.iter().all(|w| w.0 != id) {
                    return self.handle(*msg);
                }
                self.swap_window(id);
                let outer = self.swapped.replace(id);
                let pointed = self.is_space_window(id).then(|| self.pointed());
                let task = self.handle(*msg);
                let task = Task::batch([task, pointed.map_or_else(Task::none, |p| self.reveal_pointed(p))]);
                self.swapped = outer;
                self.swap_window(id);
                let task = task.map(move |m| UiMessage::InWindow(id, Box::new(m)));
                let (opener, space) = (self.carousel_opener(id), self.is_space_window(id));
                let pane = &mut self.chat_windows.iter_mut().find(|w| w.0 == id).expect("an open chat window").1;
                // A chat window closes when it leaves its chat, and a "Media in %s" window when its carousel closes;
                // a space window stays on its space.
                let close = if opener.is_some() { pane.carousel.is_none() } else { pane.selected_chat_id.is_none() && !space };
                if close {
                    return Task::batch([task, self.close_window(id)]);
                }
                // Desktop's thread window shows its carousel in its "Media in %s" window.
                let thread = pane.thread_root.is_some();
                return match pane.carousel.take_if(|_| thread) {
                    Some(c) => Task::batch([task, self.show_carousel_window(id, c)]),
                    None => task,
                };
            }
            // A sign-in through the Desktop API goes on to the check of encrypted messaging, like a sign-in here.
            UiMessage::StoreChanged
                if self.login_window.is_some() && !self.login.busy && self.login.signing_in() && self.store.read().signed_in() =>
            {
                return self.check_e2ee();
            }
            UiMessage::StoreChanged if self.store.read().session_ended => restart(),
            UiMessage::StoreChanged => {
                if let Some((room, quote)) = self.pending_dm.take_if(|(r, _)| self.store.read().resolve_chat_idx(r).is_some()) {
                    self.select_dm(&room, quote);
                }
                self.send_link();
                let st = self.store.read();
                let left = self.pane.selected_chat_id.as_deref().is_some_and(|c| st.resolve_chat_idx(c).is_none());
                self.selection.retain(|c| st.resolve_chat_idx(c).is_some());
                drop(st);
                let gone = self.close_gone_carousels();
                if left {
                    (self.pane.selected_chat_id, self.list.chat_menu) = (None, None);
                    self.select_chat(NOTE_CHAT_ID);
                }
                self.refresh_theme_and_tray();
                self.slow_sends();
                let older = self.load_older_everywhere();
                let tasks = [self.close_notifications(), self.verification_changed(), self.leave_app(), older, gone];
                return Task::batch(tasks);
            }
            UiMessage::RoomJoined(r) => self.room_joined(r),
            UiMessage::Online(on) => {
                // Desktop's `online` listener: when the network comes back, the connections of the old one reset.
                let was = std::mem::replace(&mut self.online, on);
                if on && !was && self.store.read().matrix.is_some() {
                    return Task::future(beeper_core::matrix::reset_network_connections(self.store.clone())).discard();
                }
            }
            // Desktop's `powermonitor-on-resume`: the connections of before the sleep reset, and the reminders and the
            // scheduled messages that came due during it go out, as the timers of the app do not count the sleep.
            UiMessage::Resumed => {
                let checks = [UiMessage::Reminders(reminders::Msg::Check), UiMessage::Scheduled(scheduled::Msg::Check)];
                let checks = Task::batch(checks.map(Task::done));
                return match self.store.read().matrix.is_some() {
                    true => {
                        Task::batch([checks, Task::future(beeper_core::matrix::reset_network_connections(self.store.clone())).discard()])
                    }
                    false => checks,
                };
            }
            UiMessage::PillHover(on) => self.pill_hover = on,
            UiMessage::Login(m) => {
                let screen = self.login.screen;
                let task = self.update_login(m);
                // Desktop's recovery key fields take the keyboard when their screen opens (`autoFocus`).
                let keyed = matches!(self.login.screen, login::Screen::RecoveryKey | login::Screen::ConfirmKey);
                return if keyed && self.login.screen != screen { Task::batch([task, operation::focus(verify::KEY_INPUT)]) } else { task };
            }
            UiMessage::Verify(m) => return self.update_verify(m),
            UiMessage::Reauth(m) => return self.update_reauth(m),
            UiMessage::EnterKey(m) => return self.update_enter_key(m),
            // A demo account adds none, like its Add an Account window: its login would ask the Beeper servers.
            UiMessage::OpenAddAccount(..) if self.store.read().config.demo => {}
            UiMessage::OpenAddAccount(network, login) => return self.open_add_account(&network, login),
            UiMessage::AddAccount(id, m) => return self.update_add_account(id, m),
            UiMessage::KeyPressed(key, mods) => return self.key_pressed(key, mods),
        }
        self.settle()
    }

    /// Opening links, mentions, spoilers and files.
    fn handle_links(&mut self, msg: UiMessage) -> Task<UiMessage> {
        match msg {
            UiMessage::OpenUrl(url) if url.starts_with(SPOILER) => _ = self.pane.spoilers.insert(url[SPOILER.len()..].to_string()),
            // Desktop's `b2t`: a click on a mention opens its menu.
            UiMessage::OpenUrl(url) if url.starts_with(MENTION) => {
                self.list.chat_menu = Some((format!("mention:{}", &url[MENTION.len()..]), self.cursor.get()));
            }
            UiMessage::OpenUrl(url) => {
                let (cmd, args) = open_url_or_path_command(self.os, &url);
                let open = move || match std::process::Command::new(&cmd).args(args).status() {
                    Ok(s) if s.success() => Ok(()),
                    Ok(s) => Err(format!("Could not open {url}: {cmd} {s}")),
                    Err(e) => Err(format!("Could not open {url}: {cmd}: {e}")),
                };
                return Task::perform(async { tokio::task::spawn_blocking(open).await.expect("URL opener thread") }, UiMessage::Opened);
            }
            UiMessage::Opened(r) => {
                if let Err(e) = r {
                    self.status_banner = e;
                }
            }
            // Without a file manager that selects the file, the folder opens.
            UiMessage::ShowInFolder(path) => {
                let folder = path.parent().expect("a saved file is in a folder").to_string_lossy().into_owned();
                return Task::perform(portal::show_item(path), move |r| match r {
                    Ok(()) => UiMessage::Noop,
                    Err(_) => UiMessage::OpenUrl(folder.clone()),
                });
            }
            _ => unreachable!("not a handle_links message"),
        }
        self.settle()
    }

    /// What the sync brings: upserted messages and chats, typing, and the result of pushes.
    fn handle_sync(&mut self, msg: UiMessage) -> Task<UiMessage> {
        match msg {
            UiMessage::Upserted(m) => {
                // Desktop's thread pane reads a new reply that comes into view at the bottom of the thread.
                let thread = self.pane.thread.as_ref().filter(|t| t.thread_root.is_some() && t.thread_root == m.thread_root);
                let read_thread = self.focused && !self.idle && thread.is_some_and(|t| t.scrolled_up.is_none_or(|(up, _)| !up));
                let st = self.store.read();
                let open = self.pane.selected_chat_id.as_deref().and_then(|c| st.resolve_canonical_chat_id(c));
                // A write lock moves the store generation, which empties the memo of the views, so only a change
                // takes one: a scheduled message that can be due or canceled, or the read of the thread.
                let changes = read_thread || !st.scheduled.is_empty();
                drop(st);
                let mut due = Vec::new();
                if changes {
                    let mut st = self.store.write();
                    due = st.take_due_scheduled(now_unix_millis());
                    if open.as_ref() == Some(&m.chat_id)
                        && self.pane.sched_fold == (false, false)
                        && st.scheduled.iter().any(|s| s.chat_id == m.chat_id && !s.canceled)
                    {
                        self.pane.sched_fold = (true, true);
                    }
                    if read_thread {
                        st.mark_thread_read(&m.chat_id, m.thread_root.as_deref().expect("a thread reply"), None);
                    }
                }
                if open.as_ref() == Some(&m.chat_id) {
                    self.read_open_chat();
                }
                self.send_scheduled(due);
                self.message_sound(&m);
                self.maybe_nudge(&m);
                let note = self.notify_message(&m);
                let failed = self.notify_failed(&m);
                return Task::batch([self.update(UiMessage::StoreChanged), note, failed]);
            }
            UiMessage::ChatUpserted(c) => {
                let note = self.notify_chat(&c);
                return Task::batch([self.update(UiMessage::StoreChanged), note]);
            }
            UiMessage::Typing(chat) => {
                self.typing_changed(&chat);
                let note = self.notify_typing(chat);
                return Task::batch([self.update(UiMessage::StoreChanged), note]);
            }
            UiMessage::AnimationTick => {
                self.slow_sends();
                self.confetti.take_if(|c| !c.running());
                if let Some(c) = self.confetti.as_mut() {
                    c.advance();
                }
            }
            UiMessage::Pushed(Ok(())) => {}
            UiMessage::DismissRecoveryReminder => {
                let now = beeper_core::config::now_unix_millis();
                self.patch_settings(|s| s.recovery_reminder_dismissed_at = now);
            }
            UiMessage::DismissTrialOver => {
                let now = beeper_core::config::now_unix_millis();
                self.trial_over_chat = None;
                self.patch_settings(|s| s.incognito_nudge_expired_dismissed_at = now);
            }
            UiMessage::Pushed(Err(e)) => self.fail(Toast::new(format!("Could not send to Matrix: {e}"))),
            _ => unreachable!("not a handle_sync message"),
        }
        self.settle()
    }

    /// The keys and modifiers of the windows, the hotkeys, and logout.
    fn handle_keys(&mut self, msg: UiMessage) -> Task<UiMessage> {
        match msg {
            UiMessage::Modifiers(mods) => {
                // Electron's `autoHideMenuBar`: Alt on its own shows the menu bar, and hides it again.
                let was = std::mem::replace(&mut self.mods, mods);
                match (was == Modifiers::ALT, mods == Modifiers::ALT) {
                    (false, true) if was.is_empty() => self.alt_alone = true,
                    (true, false) if mods.is_empty() && std::mem::take(&mut self.alt_alone) => {
                        if self.main_window.or(self.login_window).is_some() {
                            self.menu_bar = if self.menu_bar.is_some() { None } else { Some(None) };
                        }
                    }
                    _ => self.alt_alone = false,
                }
                if self.cycling && !mods.control() {
                    self.cycling = false;
                    if let Some(c) = self.pane.selected_chat_id.clone() {
                        self.push_history(&c);
                    }
                }
            }
            // Desktop's Escape in the search clears it, and Escape in a field of Settings takes the focus away.
            UiMessage::InputEscape(id) if Some(id) == self.settings_window => {
                let clear = self.update(UiMessage::Settings(settings::Msg::Query(String::new())));
                return Task::batch([clear, focus::blur()]);
            }
            UiMessage::InputEscape(id) => {
                return self.update(UiMessage::WindowKey(id, Key::Named(Named::Escape), keyboard::Modifiers::empty()));
            }
            UiMessage::WindowText(id, text) => return self.window_text(id, text),
            UiMessage::WindowKey(id, key, mods) => return self.window_key(id, key, mods),
            UiMessage::Commands(msgs) => return Task::batch(msgs.into_iter().map(|m| self.update(m)).collect::<Vec<_>>()),
            UiMessage::RunHotkey(name) => {
                self.list.chat_menu = None;
                return self.run_hotkey(name, 0);
            }
            UiMessage::Ask(dialog) => (self.confirm, self.list.reminder_menu) = (dialog, None),
            UiMessage::Logout => {
                self.confirm = None;
                return Task::perform(beeper_core::matrix::logout(self.store.clone()), UiMessage::LoggedOut);
            }
            UiMessage::LoggedOut(Ok(())) => restart(),
            UiMessage::LoggedOut(Err(e)) => self.fail(Toast::new(format!("Could not log out: {e}"))),
            _ => unreachable!("not a handle_keys message"),
        }
        self.settle()
    }

    /// The editors that open in their own windows: polls, spaces, groups, profiles, and the undo of an action.
    fn handle_editors(&mut self, msg: UiMessage) -> Task<UiMessage> {
        match msg {
            UiMessage::OpenPollCreator(chat) => {
                if let Some(d) = self.poll_windows.iter().find(|d| d.chat == chat) {
                    return self.raise(d.id);
                }
                let (id, open) = self.open_child(Size::new(400.0, 620.0), false);
                let question = format!("poll-{chat}");
                self.poll_windows.push(PollDraft::new(id, chat));
                open.chain(operation::focus(question))
            }
            UiMessage::Poll(id, edit) => self.poll_edit(id, edit),
            UiMessage::OpenEditSpaces => {
                self.list.chat_menu = None;
                if let Some(d) = &self.spaces_window {
                    return self.raise(d.id);
                }
                let (id, open) = self.open_child(SPACES_SIZE, true);
                let st = self.store.read();
                let order = rail_spaces(&st).into_iter().chain([SPACES_DIVIDER.into()]).chain(hidden_spaces(&st));
                let order = order.collect();
                drop(st);
                self.spaces_window = Some(SpacesDraft { id, order, search: String::new(), drag: None, menu: None, scrolled: false });
                open
            }
            UiMessage::Spaces(e) => self.spaces_edit(e),
            UiMessage::OpenEditGroup(chat) => {
                self.list.chat_menu = None;
                if let Some(d) = &self.group_window {
                    return self.raise(d.id);
                }
                let (id, open) = self.open_child(GROUP_SIZE, false);
                let st = self.store.read();
                let c = &st.chats[st.resolve_chat_idx(&chat).expect("an edited group")];
                let (title, topic) = (c.room_title().to_string(), composer_with(c.description.as_deref().unwrap_or_default()));
                drop(st);
                self.group_window = Some(with_defaults!(GroupDraft {
                    id,
                    chat,
                    title,
                    topic,
                }, default: photo, hover, personal, saving, dropping));
                open
            }
            UiMessage::OpenEditForMe(chat) => self.open_edit_for_me(chat),
            UiMessage::Group(e) => self.group_edit(e),
            UiMessage::Profile(m) => self.update_profile(m),
            UiMessage::UndoAction => {
                let Some((what, undo)) = self.undo_stack.pop() else { return Task::none() };
                let depth = self.undo_stack.len();
                let task = self.update(undo);
                self.undo_stack.truncate(depth);
                self.toast = None;
                self.status_banner = format!("{} {what}", tr("Undo:"));
                self.undo_note = Some(what);
                task
            }
            _ => unreachable!("not a handle_editors message"),
        }
    }

    /// The end of a message that did not return its own task: shows a new Matrix error, and loads the avatars and
    /// the media that the views want.
    fn settle(&mut self) -> Task<UiMessage> {
        // A write lock empties the memo of the views, so take one only for a change.
        if self.store.read().matrix_error.is_some() {
            self.status_banner = self.store.write().matrix_error.take().expect("a Matrix error");
        }
        Task::batch([self.load_avatars(), self.load_media(), self.close_unblocked_sheets()])
    }

    /// Desktop's `hydrateMissingBookmarks` while Chat Info is open: fetches the bookmarked messages of the open chat
    /// that are not loaded.
    fn load_bookmarks(&mut self) -> Task<UiMessage> {
        let st = self.store.read();
        let (Some(client), Some(chat), true) = (st.matrix.clone(), self.pane.selected_chat_id.clone(), self.show_right_panel) else {
            return Task::none();
        };
        let missing = st.bookmarks.iter().filter(|(t, b)| b.room_id == chat && st.loaded(t).is_none());
        let missing: Vec<String> =
            missing.filter(|(t, _)| !st.bookmarked.contains_key(*t) && !self.hydrating.contains(*t)).map(|(t, _)| t.clone()).collect();
        let account = st.resolve_chat_idx(&chat).map(|i| st.chats[i].account_id.clone());
        drop(st);
        let Some(account) = account else { return Task::none() };
        self.hydrating.extend(missing.iter().cloned());
        Task::batch(missing.into_iter().map(|t| {
            let fetch = beeper_core::matrix::bookmarked_message(client.clone(), chat.clone(), t.clone(), account.clone());
            Task::perform(fetch, move |m| UiMessage::Info(info::Msg::BookmarkHydrated(t.clone(), m.map(Box::new))))
        }))
    }

    fn patch_settings(&mut self, f: impl FnOnce(&mut BeeperSettings)) {
        self.store.write().update_settings(f);
        self.refresh_theme_and_tray();
    }

    pub fn subscription(&self) -> Subscription<UiMessage> {
        let system = iced::system::theme_changes().map(|a0| UiMessage::Settings(settings::Msg::SystemTheme(a0)));
        let shot = self.shot.map(|_| {
            iced::event::listen_raw(|e, _, id| {
                matches!(e, Event::Window(window::Event::RedrawRequested(_))).then_some(UiMessage::Window(windows::Msg::Drawn(id)))
            })
        });
        Subscription::batch(
            self.store_feeds()
                .into_iter()
                .chain([window_events(), system])
                .chain(shot)
                .chain(self.key_events())
                .chain(self.press_events())
                .chain(self.drag_events())
                .chain(self.clocks())
                .chain(self.desktop_events())
                .chain(self.audio_ticks())
                .chain(self.transcribe_ticks())
                .chain(self.server_ticks())
                .chain(self.audio_drag())
                .chain(self.record_events())
                .chain(self.video_ticks())
                .chain(self.view_once_ticks())
                .chain(self.theme_ticks())
                .chain(self.idle_events())
                .chain(self.global_keys()),
        )
    }

    /// Desktop's global hotkeys, which it registers when they have keys.
    fn global_keys(&self) -> Option<Subscription<UiMessage>> {
        #[cfg(target_os = "linux")]
        {
            let st = self.store.read();
            let keys = global_keys::GLOBAL.iter().map(|&n| (n, st.settings.hotkey_keys(n).to_string()));
            Some(global_keys::subscription(keys.filter(|(_, k)| k != "disabled").collect()))
        }
        #[cfg(not(target_os = "linux"))]
        None
    }

    /// The feeds of the store and the frames of GTK's title bars.
    fn store_feeds(&self) -> [Subscription<UiMessage>; 6] {
        let frame_ready = Subscription::run(|| {
            iced::futures::stream::unfold((), |()| async {
                FRAME_READY.notified().await;
                Some((UiMessage::Window(windows::Msg::FrameReady), ()))
            })
        });
        let changes = Subscription::run_with(StoreFeed(self.store.clone(), 0), |f| {
            feed(f.0.read().ws_tx.subscribe(), |e| match (e.event_type.as_str(), e.message, e.chat) {
                ("message.upserted", Some(m), _) => UiMessage::Upserted(Box::new(m)),
                ("chat.upserted", _, Some(c)) => UiMessage::ChatUpserted(Box::new(c)),
                ("chat.typing", ..) => UiMessage::Typing(e.chat_id.expect("typing events name the chat")),
                _ => UiMessage::StoreChanged,
            })
        });
        let focus = Subscription::run_with(StoreFeed(self.store.clone(), 1), |f| {
            feed(f.0.read().focus_tx.subscribe(), |a0| UiMessage::Window(windows::Msg::FocusRequested(a0)))
        });
        let tokens = Subscription::run_with(StoreFeed(self.store.clone(), 2), |f| {
            feed(f.0.read().connect_tx.subscribe(), |(id, outcome)| UiMessage::Integrations(integrations::Msg::Request(id, outcome)))
        });
        let launches = Subscription::run_with(StoreFeed(self.store.clone(), 3), |f| {
            feed(f.0.read().launch_tx.subscribe(), |a0| UiMessage::Window(windows::Msg::SecondInstance(a0)))
        });
        // An incoming call the sync loop has accepted starts its audio.
        let calls = Subscription::run_with(StoreFeed(self.store.clone(), 4), |f| {
            feed(f.0.read().call_tx.subscribe(), |_| UiMessage::Call(call::Msg::StartAudio))
        });
        [changes, focus, tokens, launches, calls, frame_ready]
    }

    /// The keys that [`window_events`] leaves to the focused control, while a view takes them.
    fn key_events(&self) -> impl Iterator<Item = Subscription<UiMessage>> {
        let viewer = self.media_window.as_ref().is_some_and(|w| w.viewer.is_some());
        let carousel = (viewer || self.panes().any(|p| p.carousel.is_some())).then(|| {
            iced::event::listen_with(|e, _, id| match e {
                Event::Keyboard(keyboard::Event::KeyPressed { key: Key::Character(c), modifiers, .. })
                    if modifiers.is_empty() && matches!(c.as_str(), "d" | "r") =>
                {
                    Some(UiMessage::WindowKey(id, Key::Character(c), modifiers))
                }
                _ => None,
            })
        });
        // The Page Up and Page Down of the open dropdown of a phone field, which [`window_events`] does not send.
        let dropdown = self.add_accounts.iter().any(|a| self.add_account_dropdown(a.id)).then(|| {
            iced::event::listen_with(|e, _, id| match e {
                Event::Keyboard(keyboard::Event::KeyPressed { key: key @ Key::Named(Named::PageUp | Named::PageDown), .. }) => {
                    Some(UiMessage::AddAccount(id, add_account::AddMsg::Key(key)))
                }
                _ => None,
            })
        });
        // Delete in the slots of the sign-in code, which [`window_events`] does not send.
        let code_delete = (self.login.screen == login::Screen::Code).then(|| {
            iced::event::listen_with(|e, _, id| match e {
                Event::Keyboard(keyboard::Event::KeyPressed { key: key @ Key::Named(Named::Delete), modifiers, .. }) => {
                    Some(UiMessage::WindowKey(id, key, modifiers))
                }
                _ => None,
            })
        });
        carousel.into_iter().chain(dropdown).chain(code_delete)
    }

    /// The presses of the mouse while they do something.
    fn press_events(&self) -> impl Iterator<Item = Subscription<UiMessage>> {
        let rail_press = (self.rail_hover.is_some() && self.rail_drag.is_none())
            .then(|| iced::event::listen_with(|e, _, _| left_press(&e).then_some(UiMessage::Rail(rail::Msg::Press))));
        // Chromium moves the keyboard focus away from the focused control on a mouse press.
        let focus_press = self.key_focused().then(|| {
            iced::event::listen_with(|e, _, id| match e {
                Event::Mouse(mouse::Event::ButtonPressed(_)) => Some(UiMessage::Focus(focus::Msg::Press(id))),
                _ => None,
            })
        });
        let pin_press = (self.pin_hover.is_some() && self.pin_drag.is_none())
            .then(|| iced::event::listen_with(|e, _, _| left_press(&e).then_some(UiMessage::Pins(pins::Msg::Press))));
        rail_press.into_iter().chain(focus_press).chain(pin_press)
    }

    /// The moves and releases of the mouse while something drags.
    fn drag_events(&self) -> impl Iterator<Item = Subscription<UiMessage>> {
        let drag = self.dragging.then(|| {
            iced::event::listen_with(|e, _, _| Some(UiMessage::Rail(drag_event(&e)?.map_or(rail::Msg::ResizeEnd, rail::Msg::ResizeMoved))))
        });
        let thread_drag =
            self.thread_drag.then(|| iced::event::listen_with(|e, _, _| Some(UiMessage::Thread(threads::Msg::Drag(drag_event(&e)?)))));
        let pin_drag = self.pin_drag.is_some().then(|| {
            iced::event::listen_with(|e, _, _| Some(UiMessage::Pins(drag_event(&e)?.map_or(pins::Msg::DragEnd, pins::Msg::DragMoved))))
        });
        let rail_drag = self.rail_drag.is_some().then(|| {
            iced::event::listen_with(|e, _, _| Some(UiMessage::Rail(drag_event(&e)?.map_or(rail::Msg::DragEnd, rail::Msg::DragMoved))))
        });
        let poll_drag =
            self.poll_windows.iter().any(|d| d.dragging.is_some()).then(|| {
                iced::event::listen_with(|e, _, id| drag_event(&e)?.is_none().then_some(UiMessage::Poll(id, PollEdit::Grab(None))))
            });
        let time_drag = self.time_edit.drag.is_some().then(|| {
            iced::event::listen_with(|e, _, _| {
                let end = UiMessage::TimeSuggestions(time_suggestions::Msg::Grab(None));
                drag_event(&e)?.is_none().then_some(end)
            })
        });
        let drags = drag.into_iter().chain(thread_drag).chain(pin_drag).chain(rail_drag);
        drags.chain(poll_drag).chain(time_drag)
    }

    /// The clocks of the timers that are due, and of the animations that go on.
    fn clocks(&self) -> impl Iterator<Item = Subscription<UiMessage>> {
        let due = {
            let st = self.store.read();
            let pending = st.chats.iter().filter(|c| !self.expired(c));
            let send = st.scheduled.iter().filter(|s| !s.canceled).map(|s| s.send_on);
            let send = send.chain(self.pane.send_later.map(|c| c.0)).min();
            let chats = pending.filter_map(|c| Some(c.reminder.as_ref()?.remind_at_ms));
            let messages = (st.message_reminders.iter())
                .filter(|(id, r)| self.reminded.get(*id) != Some(&r.remind_at_ms) && reminders::message_reminders_on(&st))
                .map(|(_, r)| r.remind_at_ms);
            let snoozes = st.chats.iter().filter_map(|c| c.snoozed_until_ms).filter(|&at| at > self.snooze_clock);
            (chats.chain(messages).chain(snoozes).min(), send)
        };
        let wait = |at: i64| std::time::Duration::from_millis((at - now_unix_millis()).max(1) as u64);
        let late = {
            let st = self.store.read();
            let open = self.panes().filter_map(|p| p.selected_chat_id.as_ref()).map(|c| st.chat_timeline(c));
            let echoes = open.flatten();
            let echoes = echoes.filter(|m| m.send_error.is_none() && pending(&st, m));
            echoes.map(still_sending_at).filter(|&at| at > now_unix_millis()).min()
        };
        // "Sending..." turns into "Still sending..." at its time, and a send that takes long says so.
        let slow = self.slow_send_due().filter(|&at| at > now_unix_millis());
        let late = late.into_iter().chain(slow).min().map(|at| iced::time::every(wait(at)).map(|_| UiMessage::AnimationTick));
        // Desktop's `buildMessageListData` watches the clock until the next timer of the open chats runs out, or for
        // an hour at most.
        let expiry = {
            let (st, now) = (self.store.read(), now_unix_millis());
            let open = self.panes().filter_map(|p| p.selected_chat_id.as_ref()).map(|c| st.chat_timeline(c));
            let left = open.flatten().filter_map(|m| match m.expiry(now) {
                Some(Countdown::Left(left)) if left > 0 => Some(left),
                _ => None,
            });
            left.min().map(|left| iced::time::every(Duration::from_millis(left.min(3_600_000))))
        };
        let expiry = expiry.map(|e| e.map(|_| UiMessage::AnimationTick));
        let remind = due.0.map(|at| iced::time::every(wait(at)).map(|_| UiMessage::Reminders(reminders::Msg::Check)));
        let send = due.1.map(|at| iced::time::every(wait(at)).map(|_| UiMessage::Scheduled(scheduled::Msg::Check)));
        let typed = self.typing.values().min();
        let typing = typed.map(|t| {
            let left = TYPING_STOP.saturating_sub(t.elapsed()).max(Duration::from_millis(1));
            iced::time::every(left).map(|_| UiMessage::TypingTick)
        });
        let queued = self.queued.iter().map(|q| q.due).min();
        let queued = queued.map(|at| iced::time::every(wait(at)).map(|_| UiMessage::Composer(composer::Msg::SendQueued(None))));
        let toast = self.toast_running().then(|| iced::time::every(TOAST_TICK).map(|_| UiMessage::Toast(toasts::Msg::Tick)));
        let tick = self.animated().then(|| iced::time::every(FRAME).map(|_| UiMessage::AnimationTick));
        // The scroll button that waits to fade in wakes the animation clock at the end of the wait.
        let now = std::time::Instant::now();
        let wake = self.panes().filter_map(message::scroll_fade_due).filter(|&at| at > now).min();
        let wake = wake.map(|at| iced::time::every(at - now).map(|_| UiMessage::AnimationTick));
        let due = self.panes().any(|p| p.draft_due);
        let drafts = due.then(|| iced::time::every(std::time::Duration::from_secs(5)).map(|_| UiMessage::SaveDrafts));
        let timers = remind.into_iter().chain(late).chain(expiry).chain(send).chain(queued).chain(typing);
        timers.chain(drafts).chain(toast).chain(tick).chain(wake)
    }

    /// An animation goes on, which redraws at 50 frames a second.
    fn animated(&self) -> bool {
        // The loading of older messages and the fade of the scroll button, in each chat window too.
        let now = std::time::Instant::now();
        let moving = |p: &Pane| p.top.loading.is_some() || message::scroll_fade_due(p).is_some_and(|at| at <= now);
        // The fade-in of the reply chain, in the thread panes too.
        let replies = |p: &Pane| p.reply_thread.is_some() && p.reply_opened.is_some_and(|t| t.elapsed() < message::REPLIES_RISE);
        let rising = {
            let st = self.store.read();
            let last = self.pane().selected_chat_id.as_ref().and_then(|c| st.chat_timeline(c).last().copied());
            last.is_some_and(|m| send_rise(&st, m).is_some())
        };
        let animated = rising
            || self.panes().any(moving)
            || self.panes().flat_map(|p| std::iter::once(p).chain(p.thread.as_deref())).any(replies)
            || self.flash.as_ref().is_some_and(|(_, at)| at.elapsed().as_secs_f32() < 1.5)
            || self.typing_shown.values().any(|t| t.2.elapsed() < message::TYPING_FADE)
            || self.pref_flash.is_some_and(|(_, at)| at.elapsed().as_secs_f32() < 2.0)
            || (self.login_window.is_some() && (self.login.busy || self.login.animated()))
            || self.reauth.busy
            || self.enter_key.busy
            || self.add_accounts.iter().any(add_account::AddAccount::spinning)
            || self.nickname_windows.iter().any(|d| d.saving)
            || !self.pressing.is_empty()
            || !self.fetching.is_empty()
            || self.group_window.as_ref().is_some_and(|d| d.saving)
            || self.hover_fading()
            || self.nudges.shaking()
            || self.confetti.is_some()
            || self.sidebar_progress().is_some()
            || self.pins_sliding()
            || self.panes().any(message::flyover_revealing);
        // The tab slide and the skeleton tiles of the Media window.
        let media = self
            .media_window
            .as_ref()
            .is_some_and(|w| w.loading.is_some() || w.tab_at.is_some_and(|(_, at)| at.elapsed().as_secs_f32() < TAB_SLIDE));
        animated || media
    }

    /// The tray, the network portal and the notifications of the desktop.
    fn desktop_events(&self) -> impl Iterator<Item = Subscription<UiMessage>> {
        // Desktop's tray menu takes the keys of the Minimize To Tray and Quit App hotkeys.
        let tray = (cfg!(target_os = "linux") && self.store.read().settings.on("showTrayIcon")).then(|| {
            let keys = tray_hotkeys(&self.store.read().settings);
            Subscription::run_with(keys, tray::events).map(|a0| UiMessage::Window(windows::Msg::Tray(a0)))
        });
        let online = cfg!(target_os = "linux").then(|| Subscription::run(portal::online).map(UiMessage::Online));
        let resumed = cfg!(target_os = "linux").then(|| Subscription::run(portal::resumed).map(|()| UiMessage::Resumed));
        let notes = (!self.notifications.is_empty() || self.verify.note.is_some())
            .then(|| Subscription::run(notify::events).map(UiMessage::Notify));
        tray.into_iter().chain(online).chain(resumed).chain(notes)
    }

    pub fn view(&self, id: window::Id) -> El<'_> {
        let st = self.store.read();
        OVERRIDES.with(|o| *o.borrow_mut() = st.sender_overrides());
        let arrow = !st.settings.on("pointerCursor");
        self.animate.set(st.settings.on("animateAvatars") && self.shows());
        drop(st);
        crate::lottie::set_scale(self.screen_scale * self.zoom * text_scale());
        self.drawing.set(self.chat_windows.iter().any(|w| w.0 == id).then_some(id));
        self.in_media.set(self.media_window.as_ref().is_some_and(|w| w.id == id));
        crate::style::redacted_mode(self.redacted);
        let el = cursor::root(self.view_window(id), arrow, &self.cursor, id);
        self.drawing.set(None);
        self.in_media.set(false);
        let el = match self.chat_windows.iter().any(|w| w.0 == id) {
            true => Element::from(el).map(move |m| UiMessage::InWindow(id, Box::new(m))),
            false => el.into(),
        };
        self.wants.watch(el, UiMessage::LoadWanted)
    }

    fn view_window(&self, id: window::Id) -> El<'_> {
        if Some(id) == self.settings_window && !self.store.read().signed_in() {
            // Desktop's `InnerApp` draws nothing in a secondary window before sign-in.
            Space::new().into()
        } else if Some(id) == self.settings_window {
            self.view_settings()
        } else if let Some(w) = self.media_window.as_ref().filter(|w| w.id == id) {
            self.view_media(w)
        } else if self.pip.as_ref().is_some_and(|p| p.0 == id) {
            self.view_pip()
        } else if Some(id) == self.login_window {
            self.view_login()
        } else if Some(id) == self.verify.window {
            self.view_verify()
        } else if Some(id) == self.reauth.window {
            self.view_reauth()
        } else if Some(id) == self.enter_key.window {
            self.view_enter_key()
        } else if let Some(m) = self.modal_at(id) {
            self.view_modal(m)
        } else if let Some(a) = self.add_accounts.iter().find(|a| a.id == id) {
            self.view_add_account(a)
        } else if Some(id) == self.networks.window {
            self.view_add_accounts()
        } else if let Some((_, chat)) = self.theme_windows.iter().find(|w| w.0 == id) {
            self.view_chat_theme(chat)
        } else if let Some((_, chat)) = self.labels_windows.iter().find(|w| w.0 == id) {
            self.view_edit_labels(chat)
        } else if let Some(d) = self.poll_windows.iter().find(|w| w.id == id) {
            self.view_poll_creator(d)
        } else if let Some(d) = self.label_window.as_ref().filter(|d| d.id == id) {
            self.view_create_label(d)
        } else if let Some(w) = self.label_settings.iter().find(|w| w.id == id) {
            self.view_label_settings(w)
        } else if let Some(d) = self.merge_window.as_ref().filter(|d| d.id == id) {
            self.view_merge_editor(d)
        } else if let Some(d) = self.spaces_window.as_ref().filter(|d| d.id == id) {
            self.view_edit_spaces(d)
        } else if let Some(d) = self.group_window.as_ref().filter(|d| d.id == id) {
            self.view_edit_group(d)
        } else if let Some(d) = self.nickname_windows.iter().find(|d| d.id == id) {
            self.view_nickname(d)
        } else if Some(id) == self.blocked_window {
            self.view_blocked_users()
        } else if Some(id) == self.how_window {
            self.view_how_it_works()
        } else if let Some((_, chat, mid)) = self.vote_windows.iter().find(|w| w.0 == id) {
            self.view_poll_votes(chat, mid)
        } else if self.chat_windows.iter().any(|w| w.0 == id && w.1.selected_chat_id.is_none())
            && !self.is_space_window(id)
            && self.carousel_opener(id).is_none()
        {
            // A chat window that left its chat closes, and draws nothing until it is closed.
            Space::new().into()
        } else if self.chat_windows.iter().any(|w| w.0 == id && w.1.info) {
            self.view_info()
        } else {
            self.view_main()
        }
    }

    /// The rail, the chat list and the open chat.
    fn view_body(&self, open: bool) -> El<'_> {
        let p = &self.pal;
        let grip = mouse_area(container(Space::new()).width(5).height(Fill))
            .on_press(UiMessage::Rail(rail::Msg::ResizeStart))
            .on_double_click(UiMessage::Rail(rail::Msg::ResetWidth))
            .interaction(mouse::Interaction::ResizingHorizontally);
        let thread = open && self.creating_chat.is_none() && self.selection.is_empty() && self.pane().thread.is_some();
        let pane = match self.creating_chat {
            Some(_) => self.view_new_chat(),
            None if open && !thread => self.view_conversation(),
            None => container(Space::new()).width(Fill).height(Fill).style(fill_box(p.card, 10.0)).into(),
        };
        let info = (self.show_right_panel && open && !thread).then(|| self.view_info());
        let pad = Padding::new(8.0).left(if self.sidebar_hidden { 8.0 } else { 0.0 });
        let right: El<'_> = if self.unread_view && !open && self.creating_chat.is_none() {
            container(self.view_unread_threads()).padding(pad).into()
        } else if thread {
            iced::widget::responsive(move |size| self.view_split(size.width, pad)).into()
        } else if self.selection.is_empty() {
            row![container(pane).padding(pad).width(Fill)].push(info).into()
        } else {
            let content = container(row![pane].push(info)).padding(8).style(fill_box(p.selected, 18.0));
            column![self.view_selection_head(), content, self.view_selection_bar()].spacing(8).padding(pad).into()
        };
        let shown = self.store.read().settings.on("showSidebar");
        let rail = (shown && !self.sidebar_hidden).then(|| self.view_rail());
        let sidebar = (!self.sidebar_hidden).then(|| self.view_sidebar());
        // Desktop's `.left` transition: the space bar and the chat list slide out to nothing when they hide, at once
        // empty, and slide back in when they show.
        let left: El<'_> = match self.sidebar_progress() {
            Some(t) => {
                let full = self.sidebar_width + 68.0;
                let width = full * if self.sidebar_hidden { 1.0 - t } else { t };
                container(Row::new().push(rail).push(sidebar)).width(width).clip(true).into()
            }
            None => Row::new().push(rail).push(sidebar).into(),
        };
        let body = Row::new().push(left).push(stack![right, grip]);
        let body = crate::ui_theme::window_bg(container(body).width(Fill).height(Fill), p.backdrop, p.window);
        // Desktop's `hoveringTrigger`: with the space bar hidden, the 20px at the left edge slide it in over the list.
        let float = (!shown && !self.sidebar_hidden).then(|| -> El<'_> {
            match self.rail_float {
                true => {
                    // A rich theme's floating `account-switcher` shows `--theme-bg` the size of the window.
                    let rich = p.backdrop.filter(|b| b.rich);
                    let rail = crate::ui_theme::window_bg(self.view_rail(), rich, CLEAR).frame(self.pane.size);
                    let rail = container(rail).height(Fill).style(|_: &Theme| container::Style {
                        shadow: Shadow { color: Color::BLACK.scale_alpha(0.2), offset: Vector::ZERO, blur_radius: 16.0 },
                        ..Default::default()
                    });
                    // Over the space bar, so its buttons do not hide the pointer from the area.
                    let watch = mouse_area(Space::new().width(68).height(Fill)).on_exit(UiMessage::Rail(rail::Msg::Float(false)));
                    stack![rail, watch].into()
                }
                false => mouse_area(Space::new().width(20).height(Fill)).on_enter(UiMessage::Rail(rail::Msg::Float(true))).into(),
            }
        });
        stack![body].push(float).into()
    }

    pub fn view_main<'a>(&'a self) -> El<'a> {
        OVERRIDES.with(|o| *o.borrow_mut() = self.store.read().sender_overrides());
        let st = self.store.read();
        // The sync task can drop a chat before StoreChanged reaches update.
        let known = |c: &str| {
            let chat = ["info:", "copy:", SNOOZE_MENU, behavior::BEHAVIOR_MENU].iter().find_map(|k| c.strip_prefix(k));
            let chat = chat.unwrap_or(c);
            let chat = chat.split_once('\n').map_or(chat, |k| k.0);
            let pair = ["member:", "bookmark:", "contact:", "card:", "mention:"].iter().find_map(|k| chat.strip_prefix(k));
            let chat = pair.map_or(chat, |k| k.split_once(' ').map_or(k, |k| k.0));
            c == RAIL_MORE
                || c == RAIL_MENU
                || c == SIDEBAR_MENU
                || c == SPACE_SHEET
                || c == SWITCH_CARD
                || c.starts_with("draft:")
                || c.starts_with("vcard:")
                || c.starts_with("account:")
                || c.starts_with("head:")
                || st.resolve_chat_idx(chat).is_some()
        };
        let shown = self.pane().selected_chat_id.as_deref().is_some_and(known);
        let open = self.creating_chat.is_none() && shown;
        let menu_open = self.list().chat_menu.as_ref().is_some_and(|(c, _)| known(c));
        drop(st);
        let in_main = self.drawing.get().is_none();
        // The menus of a chat list show in its window: the main window or a space window.
        let in_list = in_main || self.list().locked;
        let base = match (in_main, self.list().locked) {
            (true, _) => self.view_full_video(false).unwrap_or_else(|| self.view_body(open)),
            (false, true) => self.view_space_window(shown),
            (false, false) => {
                let body = container(match shown {
                    true if self.pane().thread_root.is_some() => self.view_thread_window(),
                    true => self.view_conversation(),
                    false => Space::new().into(),
                });
                let body = body.padding(8).width(Fill).height(Fill);
                crate::ui_theme::window_bg(body, self.pal.backdrop, self.pal.window).into()
            }
        };
        let (base, menu_drop) = if in_main { self.with_menu_bar(base) } else { (base, None) };
        let modal = match (&self.quick_look_target, self.show_command_palette) {
            (Some((title, detail)), _) => Some(self.view_quick_look(title, detail)),
            (None, true) => Some(self.view_command_palette()),
            (None, false) => self.forward.as_ref().map(|f| self.view_forward(f)),
        };
        let scrim = modal.filter(|_| in_main).map(|m| {
            let m = container(mouse_area(m).on_press(UiMessage::Noop)).center(Fill);
            // The command bar, whose Forward is a submenu, fades its dimmer in.
            let m: El = match self.quick_look_target {
                Some(_) => m.style(fill_box(Color::from_rgba(0.0, 0.0, 0.0, 0.2), 0.0)).into(),
                None => crate::anim::dimmer(m),
            };
            backdrop(m).on_press(UiMessage::CloseModals)
        });
        let select = self.search_select.filter(|_| self.show_command_palette).map(|(chip, at)| {
            backdrop(
                container(mouse_area(self.view_search_select(chip, at)).on_press(UiMessage::Noop))
                    .padding(Padding::ZERO.left(at.x).top(at.y))
                    .width(Fill)
                    .height(Fill),
            )
            .on_press(UiMessage::CommandBar(commands::Msg::SearchSelect(None)))
        });
        // A menu whose place does not come from its size.
        let fixed = |m: El<'a>, x: f32, y: f32| menu_keys::menu_at(m, None, move |_, _| Point::new(x, y));
        let filter_menu = self.list().show_filter_menu.then(|| fixed(self.view_filter_menu(), self.sidebar_width - 22.5, 26.0));
        let reminder_menu = self.list().reminder_menu.map(|at| fixed(self.view_reminder_menu(), at.x, at.y));
        let rate_menu = self.audio.menu.map(|at| match self.audio.pill {
            true => {
                let size = self.pane().size;
                let x = at.x.min(size.width - 233.0 - voice::rate_menu_w() - 8.0);
                let y = at.y.min(size.height - 8.0 - menu_pitch() - 8.0);
                let top = if self.audio.sub { y.min(size.height - 8.0 - 8.0 * menu_pitch() - 8.0) } else { y };
                fixed(self.view_pill_menu(y - top), x, top)
            }
            false => fixed(self.view_rate_menu(), at.x, at.y),
        });
        let chat_menu = self.list().chat_menu.as_ref().filter(|_| menu_open).map(|(cid, at)| {
            if let Some(key) = cid.strip_prefix("card:") {
                let (card, h) = self.view_user_card(key);
                let (x, y) = self.card_spot(*at, 30.0, h);
                return fixed(card, x, y);
            }
            if cid == SWITCH_CARD {
                let (card, h) = self.view_switch_card();
                return fixed(card, at.x - 8.0, at.y - h + 8.0);
            }
            if cid == SPACE_SHEET {
                let (sheet, w, h) = self.view_space_sheet();
                let x = if at.x + w > self.pane().size.width { at.x - w } else { at.x };
                return fixed(sheet, x, at.y.min(self.pane().size.height - h - 8.0));
            }
            self.view_chat_menu(cid, *at)
        });
        let selection_menu = self.selection_menu.map(|(i, x)| {
            let place = move |m: Size, area: Size| Point::new(x.min(area.width - m.width - 8.0), area.height - 60.0 - m.height);
            menu_keys::menu_at(self.view_selection_menu(i), None, place)
        });
        let main_menu = filter_menu.or(reminder_menu).filter(|_| in_list).or(rate_menu.filter(|_| in_main));
        let main_menu = main_menu.or(chat_menu.filter(|_| in_list));
        // Desktop's native menus take the arrows, Home, End and Enter.
        let layer =
            |m: El<'a>, close: UiMessage| -> El<'a> { backdrop(menu_keys::menu(m)).on_press(close.clone()).on_right_press(close).into() };
        let main_menu = main_menu.or(self.pane_menu()).or(selection_menu.filter(|_| in_main));
        let native = self.native_select.as_ref().filter(|_| in_main).map(|s| layer(self.view_native_select(s), UiMessage::CloseModals));
        let (menu, palette_menu) = match (self.show_command_palette || self.forward.is_some()) && self.list().chat_menu.is_some() {
            true => (None, main_menu.map(|m| layer(m, UiMessage::ChatList(chat_list::Msg::CloseMenu)))),
            false => (main_menu.map(|m| layer(m, UiMessage::CloseModals)), None),
        };
        // The menus of the thread pane, whose messages the thread pane handles.
        let menu = menu.or_else(|| {
            let open = self.pane().thread.is_some();
            self.drawing_thread.set(open);
            let thread = open.then(|| self.pane_menu()).flatten();
            self.drawing_thread.set(false);
            let thread = thread.map(|m| m.map(|m| UiMessage::InThread(Box::new(m))));
            thread.map(|m| layer(m, UiMessage::InThread(Box::new(UiMessage::CloseModals))))
        });
        let menu = menu.or_else(|| Some(layer(self.view_thread_menu(self.pane().thread_menu?), UiMessage::CloseModals)));
        let menu = menu.or_else(|| Some(layer(self.view_unread_menu(self.unread_menu?), UiMessage::CloseModals)));
        let toast = self.view_toast(true);
        let elsewhere = self.delete_in.is_some_and(|w| self.label_asking(w));
        let confirm = self.confirm.as_ref().filter(|d| !d.in_settings() && !elsewhere).map(|d| self.view_confirm(d));
        // The carousel shows over its chat, and fills a "Media in %s" window.
        let shows = |c: &&Carousel| {
            let st = self.store.read();
            let chat = st.loaded(&c.mid).map(|m| &m.chat_id);
            self.drawn_opener().is_some() || chat.is_some() && chat == self.pane().selected_chat_id.as_ref()
        };
        let carousel = self.pane().carousel.as_ref().filter(shows).and_then(|c| self.view_carousel(c));
        // Desktop portals the zoomed Chat Info avatar over the whole window.
        let thread = self.selection.is_empty() && self.pane().thread.is_some();
        let zoom = (self.info_zoom && self.show_right_panel && in_main && open && !thread).then(|| self.view_avatar_zoom());
        let window = self.pane().size;
        let hotkeys = self.hotkeys_modal.as_deref().filter(|_| in_main).map(|q| self.view_hotkeys_modal(q, window));
        // The menus and the emoji picker of the carousel show over it.
        let hover = self.view_hover_card().filter(|_| in_main);
        let quick_look = self.view_attachment_quick_look().filter(|_| in_main);
        let layers = stack![base]
            .push(toast)
            .push(quick_look)
            .push(carousel)
            .push(zoom)
            .push(self.view_view_once().filter(|_| in_main))
            .push(hover)
            .push(menu_drop)
            .push(menu)
            .push(scrim)
            .push(palette_menu)
            .push(select)
            .push(native);
        let confetti = self.confetti.as_ref().filter(|_| in_main).map(confetti::Confetti::view);
        let call = self.in_call.then(|| self.view_call_bar());
        layers.push(call).push(confirm).push(hotkeys).push(confetti).into()
    }

    /// Desktop's "Remove from Beeper" button of the delete dialog.
    fn remove_from_beeper(&mut self, ids: Vec<String>) {
        self.confirm = None;
        let mut st = self.store.write();
        ids.iter().for_each(|id| st.remove_from_beeper(id));
    }

    /// The message menu and its open submenu, the composer menus or the reaction picker of the drawn pane, placed.
    fn pane_menu<'a>(&'a self) -> Option<El<'a>> {
        let spot = |menu: El<'a>, sub: Option<El<'a>>, at: Point| menu_keys::menu_at(menu, sub, move |m, area| menu_spot(at, m, area));
        let message_menu = self.pane().message_menu.as_ref().map(|(mid, at)| {
            let menu = self.view_message_menu(mid);
            let st = self.store.read();
            let remind = || menu_card(&self.pal, Column::with_children(self.message_remind_items(&st, mid)), SUB_MENU_W[1]).into();
            let sub = self.view_speed_menu(mid).or_else(|| self.pane().remind_sub.then(remind));
            spot(menu, sub.or_else(|| self.view_voice_sub(&st, &stored(&st, mid))), *at)
        });
        let edit_menu = self.pane().edit_menu.as_ref().map(|(at, word)| spot(self.view_edit_menu(word.as_ref()), None, *at));
        let edit_menu = edit_menu.or_else(|| {
            let (ids, items, at) = self.pane().sched_menu.as_ref()?;
            Some(spot(self.view_scheduled_menu(ids, *items), None, *at))
        });
        let react = self.pane().emoji.as_ref().and_then(|pk| pk.react.as_ref()).map(|(_, at)| {
            let x = if at.x + 352.0 > self.pane().size.width { at.x - 352.0 } else { at.x };
            (self.view_emoji_picker(&self.store.read()).expect("the picker is open"), x, at.y.min(self.pane().size.height - 435.0 - 8.0))
        });
        let react = react.map(|(m, x, y)| menu_keys::menu_at(m, None, move |_, _| Point::new(x, y)));
        let gallery = self.pane().gallery_reactions.as_ref().map(|(ids, at)| {
            let at = *at;
            menu_keys::menu_at(self.view_gallery_reactions(ids), None, move |_, _| at)
        });
        message_menu.or(edit_menu).or(react).or(gallery)
    }

    /// Desktop's `searchStore.results` for the trimmed query `raw`: the chats by title and the chats by member, 13 at
    /// most to tell that there are more than 12; the 100 newest bookmarks and the 20 newest text messages; and the
    /// media, the 50 newest of the media filter or else the 10 newest images and videos. The query and the filters
    /// search with Desktop's operators. The memo keeps the finds for the query, the filters, the room and the
    /// partial matches until the store changes, so that only a key or a change of the store searches again.
    fn search_hits(&self, st: &BeeperStore, raw: &str) -> Hits {
        let (f, room) = (&self.search_filters, self.search_room.as_deref());
        let key = (raw.to_string(), f.clone(), self.search_room.clone(), self.search_partial);
        // A period filter moves with the clock, so its finds stay only for one view.
        let memo = self.memo().filter(|_| f.period.is_none());
        if let Some((_, hits)) = memo.and_then(|m| m.hits.borrow().clone()).filter(|(k, _)| *k == key) {
            return hits;
        }
        // Desktop's `searchableThreads`: the chats that are not `isHidden`, no member of a merged chat and no hidden
        // merged chat. A chat that All Chats hides stays, further down.
        let shown = |c: &&Chat| c.listed() && (f.accounts.is_empty() || f.accounts.contains(&c.account_id));
        // Desktop's `computeStatePenalty`: a low priority chat, then a chat that All Chats does not show
        // (`!shouldShowInAllChats`): snoozed, or hidden by a label or by the "Show in Inbox" of its account, unless a
        // message reminder of it is due.
        let penalty = |c: &Chat| {
            let hidden = c.flags & CHAT_HIDDEN != 0 || reminders::snoozed_until(st, c).is_some();
            (c.flags & CHAT_LOW_PRIORITY != 0, hidden && !self.due_message_reminder(st, c))
        };
        // Desktop's `threadSearcher`, whose index does not take fuzzy matches, and its `sortResults`: a chat that
        // matches by its network only comes last, then by the penalty, newest first.
        let find = |people: bool| -> Vec<usize> {
            let found = beeper_core::chat_index::search_in(st, |c| shown(&c), raw, people, false);
            let mut found: Vec<(&Chat, bool)> = found.into_iter().map(|(c, hits)| (c, !people && hits == 0)).collect();
            found.sort_by(|(a, a_net), (b, b_net)| {
                (a_net, penalty(a))
                    .cmp(&(b_net, penalty(b)))
                    .then_with(|| b.last_activity.cmp(&a.last_activity))
                    .then_with(|| a.id.cmp(&b.id))
            });
            found.into_iter().map(|(c, _)| st.chat_idx(&c.id)).collect()
        };
        let mut titled = find(false);
        let chats_shown = !raw.is_empty() && room.is_none() && f.media.is_empty();
        let mut in_groups = if chats_shown { find(true) } else { Vec::new() };
        // Desktop's `executeSearchThreads`: without a chat, the chat whose ID is the query.
        if titled.is_empty() && in_groups.is_empty() {
            titled.extend(st.resolve_chat_idx(raw).filter(|&i| st.chats[i].id == raw && shown(&&st.chats[i])));
        }
        // Desktop's `hasTextSearchQuery`.
        let text_query = raw.chars().count() > 1;
        let now = now_unix_millis();
        let ops = format!("{} {}", if text_query { raw } else { "" }, f.operators(room));
        let (opts, typed) = Search::parse(&ops, now);
        let query = |s: &Search, text: &str| match text.trim().is_empty() {
            true => s.query(st),
            false => s.query(st).phrase(text, self.search_partial),
        };
        let newest = |query: Query, n: usize, keep: &dyn Fn(&Message) -> bool| {
            let mut found = Vec::new();
            st.scan(&query, |m| {
                if m.is_deleted != Some(true) && keep(&m) {
                    found.push(m);
                }
                found.len() < n
            });
            found
        };
        let text = |m: &Message| m.text.as_deref().is_some_and(|t| !t.is_empty());
        let (bookmarks, messages) = match text_query && f.media.is_empty() {
            true => (newest(query(&opts, &typed).bookmarked(), 100, &text), newest(query(&opts, &typed), 20, &text)),
            false => Default::default(),
        };
        let media = match (f.media.is_empty(), text_query) {
            (true, false) => Vec::new(),
            (true, true) => {
                let (s, typed) = Search::parse(&format!("has:image has:video {ops}"), now);
                newest(query(&s, &typed), 10, &|_| true)
            }
            (false, _) => {
                let mut all = newest(query(&opts, &typed), 50, &|_| true);
                // Desktop's `matchedMediaRoomIDs`: the media of up to 20 chats whose titles match too.
                if text_query && room.is_none() && (1..=20).contains(&titled.len()) {
                    let mut s = Search::parse(&f.operators(None), now).0;
                    s.chats = titled.iter().map(|&i| st.chats[i].id.clone()).collect();
                    let ids: HashSet<String> = all.iter().map(|m| m.id.clone()).collect();
                    all.extend(newest(s.query(st), 50, &|m| !ids.contains(&m.id)));
                    all.sort_by(|a, b| b.sort_key.cmp(&a.sort_key));
                    all.truncate(50);
                }
                all
            }
        };
        let chats = if chats_shown { titled.into_iter().take(13).collect() } else { Vec::new() };
        in_groups.truncate(13);
        let hits = Rc::new(Found { chats, in_groups, bookmarks, media, messages });
        if let Some(m) = memo {
            *m.hits.borrow_mut() = Some((key, hits.clone()));
        }
        hits
    }

    /// All chats newest first, as indices of `chats`.
    fn chats_by_activity(&self, st: &BeeperStore) -> Rc<[usize]> {
        let memo = self.memo();
        if let Some(order) = memo.and_then(|m| m.by_activity.borrow().clone()) {
            return order;
        }
        let mut order: Vec<usize> = (0..st.chats.len()).collect();
        order.sort_by(|&a, &b| st.chats[b].last_activity.cmp(&st.chats[a].last_activity));
        let order: Rc<[usize]> = order.into();
        if let Some(m) = memo {
            *m.by_activity.borrow_mut() = Some(order.clone());
        }
        order
    }

    /// Desktop's `SwitchChatHoverCard`: "Switch Chat" and a row for each chat of the person, with the avatar, the
    /// network and the user of its account, and a check on the open chat. The card closes when the pointer leaves it.
    fn view_switch_card(&self) -> (El<'_>, f32) {
        let members = self.merged_targets(&self.store.read());
        if let Some(members) = members {
            return self.view_merged_switch_card(&members);
        }
        let p = &self.pal;
        let st = self.store.read();
        let open = self.pane.selected_chat_id.as_deref().expect("an open chat");
        let chat = &st.chats[st.resolve_chat_idx(open).expect("chat exists")];
        let targets = switch_targets(&st, chat).expect("a chat with switch targets");
        let line = || container(Space::new().width(Fill).height(1)).style(fill_box(p.chip, 0.0));
        let header = container(semi(tr("Switch Chat"), 13.0).color(p.strong)).padding(Padding::new(12.0).left(27.0).right(8.0));
        // Desktop's card is as wide as its rows, up to 300 px.
        let wide = |c: &Chat| {
            let name = text_width(network_name(&c.account_id), 15.0, Weight::Normal);
            29.0 + 28.0 + 8.0 + name.max(text_width(&account_user(&st, &c.account_id), 12.0, Weight::Normal)) + 8.0
        };
        let chats = targets.iter().map(|id| &st.chats[st.resolve_chat_idx(id).expect("a switch target exists")]);
        let w = chats.map(wide).fold(35.0 + text_width(tr("Switch Chat"), 13.0, Weight::Semibold), f32::max).min(300.0);
        let rows = targets.iter().map(|id| {
            let c = &st.chats[st.resolve_chat_idx(id).expect("a switch target exists")];
            let on = id == open;
            let r = st.bridge_accounts.iter().find(|b| b.account_id == c.account_id);
            let face = self.face(
                r.and_then(|b| b.remote_profile.as_ref()?.avatar.as_deref()),
                &default_account_user(&st, &c.account_id),
                28.0,
                0.0,
            );
            let info = column![
                txt(network_name(&c.account_id).to_string(), 15.0).line_height(lh(20.0)).color(p.strong),
                txt(account_user(&st, &c.account_id), 12.0).line_height(lh(15.0)).color(p.strong.scale_alpha(0.4)),
            ];
            let check = on.then(|| ic(icon::CHECK, 13.0).color(p.strong));
            let row = row![].push(check).push(face).push(info).spacing(8).align_y(Center);
            let pad = Padding::new(8.0).left(if on { 8.0 } else { 29.0 });
            let b = button(row).padding(pad).width(Fill).style(btn_style([CLEAR, p.hover, p.selected], [p.text; 3], 0.0));
            column![b.on_press(UiMessage::SwitchChat(id.clone()))].push((id != targets.last().expect("a target")).then(line)).into()
        });
        let h = 40.0 + targets.len() as f32 * 52.0;
        let card = column![header, line()].extend(rows).width(w.ceil());
        let card = container(card).style(shadow_box(p.menu, p.menu_border, 8.0, 16.0));
        (mouse_area(card).on_exit(UiMessage::ChatList(chat_list::Msg::CloseMenu)).into(), h)
    }

    /// Desktop's `composeSwitchTargets.onSelect`: opens the chat on the other account, and moves the draft there
    /// when that chat has none.
    fn switch_chat(&mut self, id: String) {
        self.list.chat_menu = None;
        if self.pane.selected_chat_id.as_deref() == Some(id.as_str()) {
            return;
        }
        let empty = {
            let st = self.store.read();
            let d = st.chats[st.resolve_chat_idx(&id).expect("a switch target exists")].draft.clone().unwrap_or_default();
            d.text.as_deref().unwrap_or_default().trim().is_empty() && d.attachments.is_empty()
        };
        let pane = &mut self.pane;
        let carry = empty.then(|| {
            let text = std::mem::replace(&mut pane.composer, composer_with(""));
            let (files, mentions) = (std::mem::take(&mut pane.attachments), std::mem::take(&mut pane.mentions));
            let emoticons = std::mem::take(&mut pane.emoticons);
            (text, files, mentions, std::mem::take(&mut pane.composer_links), pane.send_later.take(), emoticons)
        });
        self.select_chat(&id);
        if let Some(draft) = carry {
            let pane = &mut self.pane;
            let emoticons;
            (pane.composer, pane.attachments, pane.mentions, pane.composer_links, pane.send_later, emoticons) = draft;
            pane.emoticons.extend(emoticons);
            pane.draft_due = true;
        }
    }

    /// Waits Desktop's 300 ms before the user card shows, or 150 ms before it hides, which lets the pointer cross from
    /// the trigger to the card.
    fn settle_user_hover(&mut self) -> Task<UiMessage> {
        let h = &mut self.user_hover;
        h.r#gen += 1;
        let ms = match (h.trigger || h.card, h.shown.is_some()) {
            (true, false) => 300,
            (false, true) => 150,
            _ => return Task::none(),
        };
        let n = h.r#gen;
        let wait = async move { tokio::time::sleep(std::time::Duration::from_millis(ms)).await };
        Task::perform(wait, move |()| UiMessage::UserCard(user_card::Msg::Due(n)))
    }

    /// Where a user card `h` high shows for the pointer at `at`: centered on it, `gap` below it or above it near the
    /// bottom.
    fn card_spot(&self, at: Point, gap: f32, h: f32) -> (f32, f32) {
        let size = self.pane().size;
        let x = (at.x - CARD_W / 2.0).clamp(8.0, size.width - CARD_W - 8.0);
        let below = at.y + gap + h <= size.height;
        (x, if below { at.y + gap } else { at.y - gap - h })
    }

    /// Desktop's `BrandUserHoverCard` of the member in "chat user": the avatar over the card, the name, the
    /// username, phone number or email, and the Send Message and call buttons; and the height of the card.
    fn view_user_card(&self, key: &str) -> (El<'_>, f32) {
        let p = &self.pal;
        let st = self.store.read();
        let (cid, uid) = key.split_once(' ').expect("a chat and a user");
        let c = &st.chats[st.resolve_chat_idx(cid).expect("chat exists")];
        let u = c.participants.items.iter().find(|u| u.id == uid).expect("a member of the chat");
        let (bg, shade) = (p.card, p.hover);
        let lifted = move |r: f32| {
            move |_: &Theme| container::Style {
                background: Some(bg.into()),
                border: iced::border::rounded(r),
                shadow: iced::Shadow { color: shade, offset: iced::Vector::new(0.0, 1.0), blur_radius: 10.0 },
                ..Default::default()
            }
        };
        let name = member_name(u);
        let id = handle(u).or_else(|| u.phone_number.as_deref().map(fmt_phone)).or_else(|| u.email.clone());
        let face = container(self.face(crate::user_img(u).as_deref(), &name, 80.0, 0.0)).padding(4).style(lifted(44.0));
        let high = CARD_H + if id.is_some() { 15.0 } else { 0.0 };
        let info = column![semi(name, 14.0).line_height(lh(18.0)).color(p.strong).width(Fill).align_x(Center)]
            .push(id.map(|i| txt(i, 12.0).color(p.muted).width(Fill).align_x(Center)));
        let muted = btn_style([p.chip; 3], [p.strong; 3], 9999.0);
        let actions = (u.is_self != Some(true) && self.can(&c.account_id, "create_dm")).then(|| {
            let label = txt(tr("Send Message"), 11.0);
            let send = button(container(label).center_x(Fill)).padding([4, 8]).width(Fill).style(muted);
            let call = u.phone_number.as_ref().map(|n| {
                let open = UiMessage::Commands(vec![UiMessage::CloseModals, UiMessage::OpenUrl(format!("tel:{n}"))]);
                button(tinted(&CALL, 20.0, p.strong)).padding(4).style(muted).on_press(open)
            });
            row![send.on_press(UiMessage::Members(members::Msg::Message(cid.into(), uid.into())))].push(call).spacing(8).align_y(Center)
        });
        let high = high + if actions.is_some() { 36.0 } else { 0.0 };
        let card = column![Space::new().height(CARD_FACE_IN), info].push(actions).spacing(8).padding([8, 11]);
        let card = container(card).width(CARD_W).style(lifted(17.0));
        let face = container(face).center_x(CARD_W);
        (stack![column![Space::new().height(88.0 - 8.0 - CARD_FACE_IN), card], face].into(), high)
    }

    /// Desktop's timeline effect (`markAsRead` through the last message in view, from `onRangeChange`): while its
    /// window is focused, the open chat is read through the bottom message on screen, all of it at the bottom of the
    /// timeline, except in incognito mode, while the app is idle, and after a "Mark as Unread" from a message of the
    /// chat (`preventAutoMarkAsRead`) until you leave it.
    fn read_open_chat(&self) {
        let at_bottom = self.pane.scrolled_up.is_none_or(|(up, _)| !up);
        let shows = self.focused && self.pane.thread_root.is_none() && !self.pane.info;
        let shows = shows && !self.idle && !self.pane.keep_unread && !self.main_selecting();
        let Some(id) = self.pane.selected_chat_id.clone().filter(|_| shows) else {
            return;
        };
        if self.store.read().incognito() {
            return;
        }
        if at_bottom {
            let mut st = self.store.write();
            if let Some(idx) = st.resolve_chat_idx(&id) {
                st.mark_read(idx, false);
            }
            return;
        }
        let Some(seen) = self.pane.timeline.last_seen() else { return };
        let through = {
            let st = self.store.read();
            let chat = st.resolve_chat_idx(&id).filter(|&i| st.chats[i].is_unread());
            chat.and_then(|i| {
                let (c, merged) = (&st.chats[i], !st.members(i).is_empty());
                let read = c.last_read_message_sort_key.as_ref();
                let m = st.chat_timeline(&c.id).into_iter().find(|m| vlist::key(&m.id) == seen);
                let m = m.filter(|m| merged || read.is_none_or(|r| m.sort_key > *r));
                m.map(|m| (i, merged, m.chat_id.clone(), m.id.clone()))
            })
        };
        let mut st = self.store.write();
        match through {
            Some((i, true, _, mid)) => st.mark_union_read_through(i, &mid),
            Some((_, false, chat, mid)) => st.mark_read_through(&chat, &mid),
            None => {}
        }
    }

    fn mark_read(&self, st: &mut BeeperStore, idx: usize) {
        if self.expired(&st.chats[idx]) {
            st.set_reminder(idx, None);
        }
        st.mark_read(idx, true);
    }

    /// Desktop's `setIsArchived`: archiving marks the chat read when "Mark unread chats as read on archive" is on.
    /// Returns false for a pinned chat, which stays in the inbox.
    /// Desktop's `showArchiveToast`, `toggleThreadArchive` and `showLowPriorityToast`: `chats` moved to `on`, with the
    /// flag that Undo sets back. `many` is a selection of chats, which Undo selects again.
    fn flag_toast(&mut self, flag: ChatFlag, on: bool, chats: Vec<(String, bool)>, many: bool) {
        let n = chats.len();
        let (text, icon, open) = match flag {
            ChatFlag::Archived => {
                let text = match (many, on) {
                    (false, true) => tr("Archived").into(),
                    (false, false) => tr("Unarchived").into(),
                    (true, true) => trn("Archived %d chat", "Archived %d chats", n, &[&n]),
                    (true, false) => trn("Unarchived %d chat", "Unarchived %d chats", n, &[&n]),
                };
                (text, (!many).then_some(0), if on { InboxTab::Archived } else { InboxTab::AllChats })
            }
            _ => {
                let text = match (n, on) {
                    (1, true) => tr("Moved to Low Priority").into(),
                    (1, false) => tr("Moved to Inbox").into(),
                    (_, true) => trn("Moved %d chat to Low Priority", "Moved %d chats to Low Priority", n, &[&n]),
                    (_, false) => trn("Moved %d chat to Inbox", "Moved %d chats to Inbox", n, &[&n]),
                };
                (text, Some(if on { 2 } else { 1 }), if on { InboxTab::LowPriority } else { InboxTab::AllChats })
            }
        };
        if n > 0 {
            self.status_banner = text.clone();
            let undo = (tr("Undo"), UiMessage::ChatList(chat_list::Msg::UndoFlag(flag, chats, many)));
            let (buttons, right) = if icon.is_some() { (Vec::new(), Some(undo)) } else { (vec![undo], None) };
            let open = Some(UiMessage::ChatList(chat_list::Msg::SelectTab(open)));
            self.toast = Some(Toast { icon, strong: icon.is_some(), buttons, right, open, ..Toast::new(text) });
        }
    }

    /// The ID of a label, after its label space replaced the ID it had before the homeserver made it.
    fn label_id(&self, id: String) -> String {
        self.store.read().sent.get(&id).cloned().unwrap_or(id)
    }

    /// Desktop's `runAction`: keeps the undo of an action, and shows its `successToast` with Undo.
    fn toggle_label(&mut self, label: String, chats: Vec<String>, add: bool, toast: bool) {
        self.list.chat_menu = None;
        let label = self.label_id(label);
        let mut st = self.store.write();
        let has = |st: &BeeperStore, c: &str| st.chats[st.resolve_chat_idx(c).expect("a chat")].label_ids.contains(&label);
        let chats: Vec<String> = chats.into_iter().filter(|c| has(&st, c) != add).collect();
        for chat in &chats {
            st.set_label_room(&label, chat, add);
        }
        let name = st.labels.iter().find(|l| l.id == label).expect("a toggled label").name.clone();
        drop(st);
        let (what, text) = match add {
            true => (format!("Add to {name}"), format!("Added to {name}")),
            false => (format!("Remove from {name}"), format!("Removed from {name}")),
        };
        let open = add.then(|| UiMessage::Rail(rail::Msg::Select(Some(format!("label:{label}")))));
        self.act(what, UiMessage::Labels(labels::Msg::Toggle(label, chats, !add)), toast.then_some((text, open)));
    }

    fn act(&mut self, what: String, undo: UiMessage, toast: Option<(String, Option<UiMessage>)>) {
        if self.undo_stack.len() == UNDO_DEPTH {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push((what, undo));
        if let Some((text, open)) = toast {
            self.show(Toast { strong: true, right: Some((tr("Undo"), UiMessage::UndoAction)), open, ..Toast::new(text) });
        }
    }

    /// The text of `ExportChat`: each loaded message with its time, sender, attachments, links and reactions.
    fn export_text(&self, st: &BeeperStore) -> Option<String> {
        let text: Vec<String> = self.timeline(st).0.into_iter().map(|m| copy_text(m, true, true)).collect();
        (!text.is_empty()).then(|| text.join("\n"))
    }

    /// The end of Desktop's `createThread` and `createGroupThread`: the new chat opens, or an error toast shows.
    fn chat_created(&mut self, n: Option<u32>, account: &str, quote: Option<String>, r: Result<String, String>, action: &str) {
        if self.sticky_banner.take().is_some_and(|t| t == self.status_banner) {
            self.status_banner.clear();
        }
        if let Some(link) = self.link_to.as_mut().filter(|l| l.0 == account) {
            link.1 = r.as_ref().ok().cloned();
            if r.is_err() {
                self.link_to = None;
            }
        }
        match r {
            Ok(room) => {
                self.new_chats.retain(|d| Some(d.id) != n);
                let synced = self.store.read().resolve_chat_idx(&room).is_some();
                match synced {
                    true => self.select_dm(&room, quote),
                    false => (self.creating_chat, self.pending_dm) = (None, Some((room, quote))),
                }
            }
            Err(e) => {
                let st = self.store.read();
                let me = account_user(&st, account);
                let text = trf("Something went wrong %1$s (%2$s)\n%3$s", &[&action, &me, &e]);
                drop(st);
                self.show(Toast { buttons: vec![(tr("Copy Error"), UiMessage::Message(message::Msg::CopyText(e)))], ..Toast::new(text) });
            }
        }
        self.send_link();
    }

    fn show(&mut self, t: Toast) {
        self.status_banner = t.text.clone();
        self.toast = Some(t);
    }

    /// Desktop's `searchUsers` on the accounts whose bridge has the `search` capability, or only on `only`. Desktop's
    /// `canSearchUsersByName` leaves out the Matrix account unless "Include Matrix results in Start New Chat" is on.
    fn search_users(&mut self, q: &str, only: Option<String>) -> Task<UiMessage> {
        let st = self.store.read();
        let prefs = st.synced_prefs.get(beeper_core::prefs::DESKTOP_PREFS);
        let matrix = prefs.is_some_and(|p| p[beeper_core::prefs::INCLUDE_MATRIX_ACCOUNT_SEARCH] == true);
        let accounts: Vec<String> = rail_accounts(&st)
            .into_iter()
            .filter(|a| self.can(a, "create_dm") && self.can(a, "search") && only.as_ref().is_none_or(|o| o == a))
            .filter(|a| matrix || a != "hungryserv")
            .collect();
        drop(st);
        if accounts.is_empty() {
            return Task::none();
        }
        self.new_chat_search = Some((q.into(), accounts.len(), Vec::new()));
        Task::batch(accounts.into_iter().map(|a| {
            let (found, q) = (self.bridge(&a).search_users(q.into()), q.to_string());
            Task::perform(found, move |r| UiMessage::NewChat(new_chat::Msg::SearchedUsers(q.clone(), a.clone(), r)))
        }))
    }

    /// Desktop's `ix`: the users of a phone number, email or username on the accounts. An account with `any_phone`
    /// reaches a phone number at once; the others ask the bridge with `resolve_identifier`.
    /// Desktop's `sit`: on each account, the user of a contact of its contact list (`known`, as its account and user),
    /// a phone number that the network takes as is, and the lookups of the phone number, email and username.
    fn resolve_identifiers(
        &self, key: &str, accounts: &[String], (phone, email, username): (Option<&str>, Option<&str>, Option<&str>),
        known: Option<(&str, User)>,
    ) -> (Networks, Task<UiMessage>) {
        let (mut nets, mut tasks) = (Vec::new(), Vec::new());
        for a in accounts {
            if let Some((_, user)) = known.as_ref().filter(|(k, _)| k == a) {
                nets.push((a.clone(), Some(Some(user.clone()))));
                continue;
            }
            let direct = phone.filter(|_| self.can(a, "any_phone"));
            if let Some(phone) = direct {
                let user = User { id: phone_digits(phone), phone_number: Some(phone.into()), ..Default::default() };
                nets.push((a.clone(), Some(Some(user))));
            }
            let asks = [("lookup_phone", phone.filter(|_| direct.is_none())), ("lookup_email", email), ("lookup_username", username)];
            for id in asks.into_iter().filter(|(c, _)| self.can(a, c)).filter_map(|(_, id)| id) {
                let (key, slot) = (key.to_string(), nets.len());
                let done = move |r| UiMessage::NewChat(new_chat::Msg::ContactNetwork(key.clone(), slot, r));
                tasks.push(Task::perform(self.bridge(a).resolve_identifier(id.into()), done));
                nets.push((a.clone(), None));
            }
        }
        (nets, Task::batch(tasks))
    }

    /// The bridge that does the `PlatformAPI` work of a chat account.
    fn bridge(&self, account_id: &str) -> beeper_core::matrix::ChatBridge {
        beeper_core::matrix::ChatBridge::of(&self.store, account_id)
    }

    /// Whether the bridge of a chat account has a `resolve_identifier` provisioning capability.
    fn can(&self, account_id: &str, capability: &str) -> bool {
        self.caps.get(account_id).is_some_and(|c| c["resolve_identifier"][capability] == true)
    }

    /// Desktop's `canCreateGroupChat`: the bridge of a chat account has `group_creation.group`.
    fn can_group(&self, account_id: &str) -> bool {
        self.caps.get(account_id).is_some_and(|c| c["group_creation"]["group"].is_object())
    }

    /// The bridge login of a chat account, for the bridge provisioning API.
    fn provision(&self, account_id: &str) -> beeper_core::matrix::Provision {
        self.store.read().provision(account_id)
    }

    fn fail(&mut self, t: Toast) {
        self.show(Toast { error: true, ..t });
    }

    /// Desktop's "Check for Updates": the updater checks the fork's testing releases, and the result toast names
    /// the newer release with its install and skip buttons. The demo never reaches the network, so it does not
    /// check either.
    fn check_for_updates(&mut self, apply: bool) -> Task<UiMessage> {
        if self.store.read().config.demo {
            self.show(Toast::new(tr("Update checks are disabled in the demo").into()));
            return Task::none();
        }
        Task::perform(beeper_core::update::check_and_install(apply, None), move |r| {
            if apply {
                UiMessage::UpdateInstalled(r)
            } else {
                UiMessage::UpdateChecked(r)
            }
        })
    }

    /// The toast of a newer release, with its install and skip buttons.
    fn offer_update(&mut self, check: beeper_core::update::UpdateCheck) {
        self.pending_update = Some(check.clone());
        let toast = trf("Update available: %s — install it and restart %s", &[&check.tag, &"Rusty-Beeper"]);
        self.show(Toast {
            buttons: vec![(tr("Install and restart"), UiMessage::InstallUpdate), (tr("Skip this version"), UiMessage::SkipUpdate)],
            ..Toast::new(toast)
        });
    }

    /// Write the time of a check to the update state of the data folder. A state that does not write does not
    /// break the check.
    fn remember_check(&self) {
        let dir = self.store.read().config.data_dir.clone();
        let mut state = beeper_core::update::load_state(&dir);
        state.last_checked = Some(beeper_core::update::now_rfc3339());
        let _ = beeper_core::update::save_state(&dir, &state);
    }

    /// Desktop's `undoLastToast`: the Undo of the toast on screen.
    fn shown_undo(&self) -> Option<UiMessage> {
        let t = self.shown_toast()?;
        t.buttons.iter().chain(&t.right).find(|b| b.0 == tr("Undo")).map(|b| b.1.clone())
    }

    fn set_archived(&self, st: &mut BeeperStore, idx: usize, on: bool) -> bool {
        if on && (!st.feature("archive-as-unread").on || st.settings.on("markReadOnArchive")) {
            self.mark_read(st, idx);
        }
        let moved = st.set_chat_flag(idx, ChatFlag::Archived, Some(on));
        if moved {
            self.last_archived.replace(Some(st.chats[idx].id.clone()));
        }
        moved
    }

    /// Desktop's `chatListItems`: the chats in list order, the pinned tiles and then the rows.
    pub(crate) fn listed_chats<'a>(&self, st: &'a BeeperStore) -> Vec<&'a Chat> {
        let (pins, rows) = self.pins_and_rows(st);
        pins.into_iter().chain(rows).collect()
    }

    /// The chat IDs in list order: the pinned tiles, then the rows.
    fn list_ids(&self, st: &BeeperStore) -> Vec<String> {
        self.listed_chats(st).iter().map(|c| c.id.clone()).collect()
    }

    /// Desktop's `nextChatListItem` and `prevChatListItem`: the chat `by` places after the open chat in the list, or
    /// after the start when the list does not show it, and none past either end.
    pub(crate) fn chat_by<'a>(&self, st: &'a BeeperStore, by: isize) -> Option<&'a Chat> {
        let chats = self.listed_chats(st);
        let at = self.pane().selected_chat_id.as_ref().and_then(|id| chats.iter().position(|c| &c.id == id));
        usize::try_from(at.map_or(-1, |a| a as isize) + by).ok().and_then(|i| chats.get(i).copied())
    }

    /// Desktop's `afterToggleArchive` and `afterToggleRead`: select a chat next to list position `at` by the `key`
    /// setting. An archived chat left the list, so the chat at `at` is the next one.
    fn after_action(&mut self, key: &str, list: &[String], at: usize, archived: bool) -> Task<UiMessage> {
        let get = |i: Option<usize>| i.and_then(|i| list.get(i));
        let (next, prev) = match archived {
            true => (get(Some(at)).or(get(at.checked_sub(1))), get(at.checked_sub(1)).or(get(Some(at)))),
            false => (get(Some(at + 1)), get(at.checked_sub(1))),
        };
        let pick = match self.store.read().settings.pref(key) {
            0 => next,
            1 => prev,
            2 => None,
            _ => return Task::none(),
        };
        match pick {
            Some(id) => self.update(UiMessage::SelectChat(id.clone())),
            None => {
                self.leave_chat(&mut self.store.write(), None);
                self.pane.selected_chat_id = None;
                Task::none()
            }
        }
    }

    /// Desktop's `hasExpiredReminder`: the reminder of the chat came due and notified.
    fn expired(&self, c: &Chat) -> bool {
        c.reminder.as_ref().is_some_and(|r| r.user_reminded_at.is_some())
    }

    /// Desktop's `earliestMessageReminder` of the chat, while message reminders are on.
    fn message_reminder_at(&self, st: &BeeperStore, c: &Chat) -> Option<i64> {
        let first = st.message_reminders_of(&c.id).first().map(|(_, r)| r.remind_at_ms);
        first.filter(|_| reminders::message_reminders_on(st))
    }

    /// Desktop's `hasDueMessageReminder`.
    fn due_message_reminder(&self, st: &BeeperStore, c: &Chat) -> bool {
        self.message_reminder_at(st, c).is_some_and(|at| at <= now_unix_millis())
    }

    /// Whether the chat list draws the chat muted: Desktop's `areNotificationsMuted` of the chat, its labels or its
    /// account, or its snooze, unless a reminder is due.
    fn list_muted(&self, st: &BeeperStore, c: &Chat) -> bool {
        (st.notifications_muted(c) || reminders::snoozed_until(st, c).is_some()) && !self.expired(c) && !self.due_message_reminder(st, c)
    }

    /// Desktop's `isMuted` row style, with a grey unread dot and count: a muted chat without unread mentions, or an
    /// archived chat.
    fn list_quiet(&self, st: &BeeperStore, c: &Chat) -> bool {
        self.list_muted(st, c) && c.unread_mentions == 0 || c.flags & CHAT_ARCHIVED != 0
    }

    /// Desktop's `.ThreadListItem-module__hoverActions` transition: the hover actions of a row fade and grow in over
    /// `--animation-timing` (0.1 s, ease-in-out) while the pointer is on it, and back out after it leaves. Gives how far
    /// in they are, or `None` when they do not show.
    pub(crate) fn hover_progress(&self, key: &str) -> Option<f32> {
        self.hover_progress_at(key, std::time::Instant::now())
    }

    /// [`Self::hover_progress`] at the time `now`.
    fn hover_progress_at(&self, key: &str, now: std::time::Instant) -> Option<f32> {
        let gone = |at: std::time::Instant| (now.saturating_duration_since(at).as_secs_f32() / HOVER_FADE).min(1.0);
        match (&self.hovered_chat, &self.unhovered) {
            (Some(k), _) if k == key => Some(crate::login::ease_in_out(self.hover_at.map_or(1.0, gone))),
            (_, Some((k, at))) if k == key && gone(*at) < 1.0 => Some(1.0 - crate::login::ease_in_out(gone(*at))),
            _ => None,
        }
    }

    /// Whether a row's hover actions are fading in or out.
    fn hover_fading(&self) -> bool {
        let fading = |at: &std::time::Instant| at.elapsed().as_secs_f32() < HOVER_FADE;
        self.hover_at.as_ref().is_some_and(fading) || self.unhovered.as_ref().is_some_and(|(_, at)| fading(at))
    }

    fn row_action<'a>(&self, s: &BeeperSettings, c: &Chat, pref: u8, t: f32) -> Option<El<'a>> {
        let unread = c.is_unread();
        let archived = c.flags & CHAT_ARCHIVED != 0;
        let (glyph, size, label, hotkey, msg) = match pref {
            _ if self.list().active_tab == InboxTab::Reminders => {
                (6, 20.0, tr("Dismiss Reminder"), None, UiMessage::Reminders(reminders::Msg::Set(c.id.clone(), None)))
            }
            _ if c.draft.is_some() => (5, 20.0, tr("Delete draft"), None, UiMessage::ChatList(chat_list::Msg::DeleteDraft(c.id.clone()))),
            0 if archived || c.flags & CHAT_PINNED == 0 => {
                let msg = UiMessage::ChatList(chat_list::Msg::ToggleFlag(c.id.clone(), ChatFlag::Archived));
                let label = if archived { tr("Unarchive") } else { trx("Archive", "button label to archive chat") };
                (usize::from(archived), 14.0, label, Some("Chat: Toggle Archive"), msg)
            }
            1 => {
                let label = tr(if unread { "Mark Read" } else { "Mark Unread" });
                (
                    2 + usize::from(!unread),
                    20.0,
                    label,
                    Some("Chat: Toggle Mark As Read"),
                    UiMessage::ChatList(chat_list::Msg::ToggleRead(c.id.clone())),
                )
            }
            2 => (4, 20.0, tr("Open Context Menu"), None, UiMessage::ChatList(chat_list::Msg::OpenMenu(c.id.clone()))),
            _ => return None,
        };
        let keys = hotkey.map_or_else(Vec::new, |h| hotkey_caps(s.hotkey_keys(h)));
        Some(self.hover_btn(glyph, size, label, keys, msg, t))
    }

    /// A hover action `t` of the way into its fade, from 30% of its size and clear to its full size and color.
    fn hover_btn<'a>(&self, glyph: usize, size: f32, label: &'a str, keys: Vec<String>, msg: UiMessage, t: f32) -> El<'a> {
        let p = &self.pal;
        let icon = tinted(&ROW_ACTIONS[glyph], size * (0.3 + 0.7 * t), p.strong.scale_alpha(t));
        let btn = button(container(icon).center(size)).bare(p.strong).padding(6);
        let tip = self.tip_caps(btn.on_press(msg).into(), label, keys, tooltip::Position::Right);
        // `.hoverActions` sits 6 px over `.actions` whatever its size, and runs out of the bottom of a compact row.
        let at = Padding::ZERO.top(22.0).right(4.0);
        crate::lift::spill(container(tip.delay(std::time::Duration::from_secs(1))).align_right(Fill).padding(at)).into()
    }

    /// Desktop's Picture in Picture window (`Gyt`): frameless and on top, 16 px from the top left corner, while the
    /// video that went on plays out of its chat or out of view. It closes when the video stops or another video
    /// plays, and when the video goes back inline (`restore_pip`). Desktop's main process makes it at least 150 px
    /// on each side and without a shadow; iced has no shadow setting on Linux, where an undecorated window has none.
    fn pip(&mut self) -> Task<UiMessage> {
        if let Some((id, mid)) = &self.pip {
            if self.video.as_ref().is_some_and(|v| &v.mid == mid) {
                return Task::none();
            }
            let id = *id;
            (self.pip, self.pip_manual, self.pip_menu) = (None, false, None);
            return self.close_window(id);
        }
        let Some(v) = self.video.as_mut().filter(|_| std::mem::take(&mut self.pip_wanted)) else {
            return Task::none();
        };
        v.set_pip(true);
        let (w, h) = v.pip_size();
        let (id, open) = window::open(window::Settings {
            size: Size::new(w as f32, h as f32),
            position: window::Position::Specific(Point::new(16.0, 16.0)),
            decorations: false,
            resizable: false,
            transparent: true,
            level: window::Level::AlwaysOnTop,
            min_size: Some(Size::new(150.0, 150.0)),
            ..Self::window_settings(Size::new(w as f32, h as f32))
        });
        self.pip = Some((id, v.mid.clone()));
        open.map(|a0| UiMessage::Window(windows::Msg::Opened(a0)))
    }

    /// Desktop's `recordDwell` of `setSelectedThread`: the chat of the main window that stays selected 3 seconds
    /// counts once, at the first message after them.
    fn dwell(&mut self) {
        if self.swapped.is_some() {
            return;
        }
        if let Some((id, since, counted @ false)) = &mut self.dwell {
            if since.elapsed() >= std::time::Duration::from_secs(3) {
                *counted = true;
                self.store.write().record_activity(id, beeper_core::store::Activity::DWELL, beeper_core::config::now_unix_millis());
            }
        }
        if self.pane.selected_chat_id.as_deref() != self.dwell.as_ref().map(|d| d.0.as_str()) {
            self.dwell = self.pane.selected_chat_id.clone().map(|id| (id, std::time::Instant::now(), false));
        }
    }

    /// Desktop's `updateLastViewedRequestsAt` when the Requests view shows, and when its requests change while it
    /// shows: it sets `com.beeper.message_requests.last_viewed_at`, which clears the dot of new requests.
    fn view_requests(&mut self) -> Task<UiMessage> {
        if self.list().active_tab != InboxTab::Requests || self.list().selected_account_filter.is_some() {
            self.seen_requests.clear();
            return Task::none();
        }
        let ids: Vec<String> = {
            let st = self.store.read();
            st.chats.iter().filter(|c| c.flags & CHAT_REQUEST != 0).map(|c| c.id.clone()).collect()
        };
        if ids.is_empty() || ids == self.seen_requests {
            return Task::none();
        }
        self.seen_requests = ids;
        let mut st = self.store.write();
        match (st.view_requests(now_unix_millis()), st.matrix.clone()) {
            (Some(content), Some(c)) => {
                let write = beeper_core::matrix::set_global(c, beeper_core::matrix::REQUESTS_VIEWED, content);
                Task::perform(write, UiMessage::Pushed)
            }
            _ => Task::none(),
        }
    }

    /// Whether one of the main window's menus is open.
    fn menu_open(&self) -> bool {
        self.popup_menu_open() || self.pane.show_attach_menu
    }

    /// Whether one of the main window's menus is open, rather than a hover card, which shows in the same place.
    fn native_menu_open(&self) -> bool {
        let card = |c: &str| c.starts_with("card:") || c == SWITCH_CARD;
        self.popup_menu_open() && !self.list().chat_menu.as_ref().is_some_and(|(c, _)| card(c))
    }

    /// Whether one of the main window's menus is open, other than the unveiled actions of the composer, which are
    /// part of Desktop's composer row.
    fn popup_menu_open(&self) -> bool {
        self.list().show_filter_menu
            || self.list().chat_menu.is_some()
            || self.pane.message_menu.is_some()
            || self.pane.thread_menu.is_some()
            || self.unread_menu.is_some()
            || self.pane.edit_menu.is_some()
            || self.pane.sched_menu.is_some()
            || self.list().reminder_menu.is_some()
            || self.audio.menu.is_some()
            || self.selection_menu.is_some()
            || self.native_select.is_some()
    }

    fn tip<'a>(
        &self, el: El<'a>, label: impl iced::widget::text::IntoFragment<'a>, keys: Vec<&'static str>, at: tooltip::Position,
    ) -> crate::popover::Tip<'a, UiMessage> {
        self.tip_caps(el, label, keys.into_iter().map(String::from).collect(), at)
    }

    /// [`Self::tip`] with the key caps of a hotkey from the settings.
    fn tip_caps<'a>(
        &self, el: El<'a>, label: impl iced::widget::text::IntoFragment<'a>, keys: Vec<String>, at: tooltip::Position,
    ) -> crate::popover::Tip<'a, UiMessage> {
        let p = &self.pal;
        let kbd = |k: String| -> El<'a> {
            let width = if k.len() == 1 { Length::Fixed(20.0) } else { Shrink };
            container(med(k, 13.0).color(p.strong)).center_x(width).center_y(20).padding([0, 2]).style(fill_box(p.chip, 4.0)).into()
        };
        let keys = (!keys.is_empty()).then(|| Row::with_children(keys.into_iter().map(kbd)).spacing(4));
        // Desktop's press on a trigger dismisses its tooltip, so none shows over the menu that the press opened.
        if self.menu_open() {
            return crate::popover::tip(tooltip(el, Space::new(), at), at);
        }
        let body = row![med(label, 13.0).color(p.strong)].push(keys).spacing(8).align_y(Center);
        // `.BrandTooltip-module__tooltip`'s 6 px margin, from the trigger and from the edges of the window.
        crate::popover::tip(tooltip(el, self.tip_card(body), at).padding(6), at)
    }

    /// The box of Desktop's `BrandTooltip`: `8px 11px` inside, the bubble radius and `--shadow-large-15`.
    fn tip_card<'a>(&self, body: impl Into<El<'a>>) -> iced::widget::Container<'a, UiMessage> {
        container(body).padding([8, 11]).style(glow_box(self.pal.card, self.pal.shadow, 17.0, 0.0, 20.0))
    }

    /// Desktop's `AppStatus` over the chat list: a `network-status` banner for each disconnected account of the
    /// selected space (`mpt`: the account of an account space, the accounts of a label's chats, or every account). A
    /// click logs it in again when its bridge asks for that, or else opens its settings. In its own space it offers
    /// "Reconnect", and elsewhere a dismiss button for the session.
    fn view_network_status(&self, st: &BeeperStore) -> Option<El<'_>> {
        let p = &self.pal;
        if !self.online {
            return None;
        }
        let space = self.list().selected_account_filter.as_deref();
        let own = space.filter(|id| rail_label(st, id).is_none()).map(|id| rail_owner(st, id));
        let label = space.and_then(|id| rail_label(st, id));
        let shown = |account: &str| match (&own, label) {
            (Some(o), _) => o == account,
            (None, Some(l)) => l.rooms.iter().any(|r| st.find_chat(r).is_some_and(|c| c.account_id == account)),
            (None, None) => true,
        };
        let banners: Vec<El<'_>> = (st.bridge_accounts.iter())
            .filter(|b| b.state == "BAD_CREDENTIALS" || b.remote_error.is_some())
            .filter(|b| shown(&b.account_id) && !self.dismissed_errors.contains(&b.account_id))
            .map(|b| {
                let again = reconnect(st, &b.account_id);
                let name = account_network(&b.bridge_id).display_name;
                let text = txt(format!("{name} {}", tr("disconnected")), 12.0).color(p.fg).width(Fill);
                let end: Option<El<'_>> = match own.is_some() {
                    true => again.is_some().then(|| semi(tr("Reconnect"), 11.0).color(p.accent).into()),
                    // Desktop's 24 px `close-small` in `--color-text-translucent-weak`.
                    false => Some(
                        button(tinted(&CLOSE_SMALL, 24.0, p.fg.scale_alpha(0.7)))
                            .bare(p.sub)
                            .on_press(UiMessage::Accounts(accounts::Msg::DismissError(b.account_id.clone())))
                            .into(),
                    ),
                };
                let icon = svg(brand_svg(brand_key(&b.account_id))).width(22).height(22);
                // `.network-status`: the 22 px icon with a 9 px margin makes the row 40 px, its items centered.
                let line = row![icon, text].push(end).spacing(8).align_y(Center).height(Fill);
                let msg = again.unwrap_or(UiMessage::Accounts(accounts::Msg::OpenSettings(b.account_id.clone())));
                let banner = button(line).padding([0, 8]).height(40).style(btn_style([p.hover; 3], [p.fg; 3], 12.0));
                banner.on_press(msg).into()
            })
            .collect();
        // `.app-status > div { margin: 8px 0 }`, whose margins collapse between banners, and the 8 px on the right.
        (!banners.is_empty()).then(|| Column::with_children(banners).spacing(8).padding(Padding::new(8.0).left(0.0)).into())
    }

    /// Desktop's message request box (`T2t`) under the messages, with its Block, Decline and Accept buttons.
    fn view_request<'a>(&self, st: &BeeperStore, chat: &Chat) -> Option<El<'a>> {
        if chat.is_request != Some(true) {
            return None;
        }
        let p = &self.pal;
        let (accept, decline) = request_answers(chat);
        let group = chat.chat_type == "group";
        // Desktop's `RequestNotice`: the person who added you, else the other person of a direct chat, which opens
        // their card.
        let other = chat.participants.items.iter().find(|u| u.is_self != Some(true)).filter(|_| !group);
        let inviter = chat.inviter().or(other).map(|u| {
            let id = handle(u).or_else(|| u.phone_number.as_deref().map(fmt_phone)).or_else(|| u.email.clone());
            (u.id.clone(), id.map_or_else(|| member_name(u), |id| format!("{} ({id})", member_name(u))))
        });
        let heading = tr(match (group, inviter.is_some()) {
            (true, true) => "Accept group invitation for \"__CHAT_TITLE__\" from __INVITER__?",
            (true, false) => "Accept group invitation for \"__CHAT_TITLE__\"?",
            (false, true) => "Accept message request from __INVITER__?",
            (false, false) => "Accept message request?",
        })
        .replace("__CHAT_TITLE__", &chat.title);
        let line = |t: &str| txt(t.to_string(), 13.0).color(p.strong);
        let heading: El = match inviter.as_ref().zip(heading.split_once("__INVITER__")) {
            Some(((uid, who), (before, after))) => {
                let who = self.user_trigger(chat, uid, line(who));
                container(row![line(before), who, line(after)].align_y(Center).wrap()).center_x(Fill).into()
            }
            None => line(&heading).width(Fill).align_x(Center).into(),
        };
        let pill = |label: &str, fg: Color, msg| {
            let label = semi(label.to_string(), 12.0);
            button(label).padding([4, 8]).style(btn_style([p.card; 3], [fg; 3], 100.0)).on_press(msg)
        };
        let id = &chat.id;
        let block = (st.can_block(chat) && !st.user_blocked(chat)).then(|| {
            let label = trx("Block", "action to block the other person in a DM");
            pill(label, ON_ERROR, UiMessage::Blocking(blocking::Msg::Ask(id.clone(), true)))
        });
        let buttons = row![]
            .push(block)
            .push(decline.then(|| pill(tr("Decline"), ON_ERROR, UiMessage::ChatList(chat_list::Msg::Delete(id.clone(), false)))))
            .push(accept.then(|| pill(tr("Accept"), p.strong, UiMessage::ChatList(chat_list::Msg::AcceptRequest(id.clone())))))
            .spacing(8);
        let body = column![heading, buttons].spacing(8).align_x(Center);
        let body = container(body).padding(12).width(Fill).max_width(388).style(fill_box(p.chip, 8.0));
        Some(container(body).padding([0, 8]).center_x(Fill).into())
    }

    /// Desktop's `oPt` Contact section of a single chat: the phone number, email and username of the other member.
    fn view_contact<'a>(&'a self, st: &BeeperStore, chat: &Chat, u: &User) -> Option<El<'a>> {
        let p = &self.pal;
        let details = [
            ("Phone", u.phone_number.as_deref().map(fmt_phone), "phone"),
            ("Email", u.email.clone(), "email"),
            ("Username", handle(u), "username"),
        ];
        let mut items: Vec<El> = details
            .into_iter()
            .filter_map(|(title, value, kind)| {
                let title = txt(tr(title), 13.0).color(p.muted);
                let menu = UiMessage::ChatList(chat_list::Msg::OpenMenu(format!("contact:{} {kind}", chat.id)));
                let value = button(txt(value?, 13.0).color(p.strong)).bare(p.strong).on_press(menu.clone());
                let value = mouse_area(value).on_right_press(menu);
                Some(column![container(title).padding([4, 0]), container(value).padding([4, 0])].into())
            })
            .collect();
        if items.is_empty() {
            return None;
        }
        let alts = if u.phone_number.is_some() { alt_chats(st, chat, u) } else { Vec::new() };
        if !alts.is_empty() {
            let accounts: Vec<String> = st.accounts.iter().map(|a| a.account_id.clone()).collect();
            let title = txt(tr("Message Other Accounts"), 13.0).color(p.muted);
            let rows = alts.iter().map(|c| {
                let icon = svg(crate::style::brand_svg(brand_key(&c.account_id))).width(16).height(16);
                let name = txt(account_display_name(st, &c.account_id, &accounts), 13.0);
                button(row![icon, name.color(p.strong)].spacing(4).align_y(Center))
                    .bare(p.strong)
                    .padding([4, 0])
                    .on_press(UiMessage::SelectChat(c.id.clone()))
                    .into()
            });
            items.push(column![container(title).padding([4, 0])].extend(rows).into());
        }
        let content = container(Column::with_children(items).spacing(4)).padding(8).width(Fill).style(fill_box(p.chip, 10.0));
        let head = container(txt(tr("Contact"), 11.0).color(p.strong)).padding(8);
        Some(column![head, content].into())
    }

    /// Desktop's `RecoveryCodeReminder`, which the flag `personal-room-overrides` or `drafts-sync` turns on: a verified
    /// device without the recovery key asks to check it, unless the user closed the reminder in the last 7 days.
    fn recovery_reminder(&self) -> bool {
        const WEEK_MS: i64 = 7 * 86_400_000;
        let st = self.store.read();
        let (s, closed) = (&st.beeper_state, st.settings.recovery_reminder_dismissed_at);
        let flag = st.feature("personal-room-overrides").on || st.feature("drafts-sync").on;
        let recent = beeper_core::config::now_unix_millis() - closed < WEEK_MS;
        flag && s.verified && s.secrets.recovery_code.is_empty() && !recent
    }

    /// Desktop's `StatusPill` toasts, which stay while their state lasts: "Offline", "Syncing..." and "Connecting...",
    /// with each sync icon. "Connecting..." names the accounts in a transient disconnect while it has the pointer.
    fn status_pills(&self) -> Vec<(Pill, String)> {
        let st = self.store.read();
        let shown = |account: &str| match &self.list().selected_account_filter {
            Some(f) => rail_owner(&st, f) == account,
            None => {
                self.list().active_tab == InboxTab::AllChats
                    && st.chats.iter().any(|c| c.account_id == account && c.is_hidden_from_inbox != Some(true))
            }
        };
        let down = st.bridge_accounts.iter().filter(|a| a.state == "TRANSIENT_DISCONNECT" && shown(&a.account_id));
        let names: Vec<&str> = down.map(|a| network_label(&a.account_id)).filter(|_| self.online).collect();
        let connecting = match names[..] {
            [] => None,
            _ if !self.pill_hover => Some(tr("Connecting...").to_string()),
            [a, b] => Some(trs("Connecting... (%1$s & %2$s)", &[a, b])),
            _ => {
                let more = names.len().saturating_sub(3);
                let more = if more > 0 { trn(", +%d more", ", +%d more", more, &[&more]) } else { String::new() };
                Some(trs("Connecting... (%s)", &[&format!("{}{more}", names[..names.len().min(3)].join(", "))]))
            }
        };
        let offline = (!self.online).then(|| (Pill::Offline, tr("Offline").to_string()));
        let syncing = st.syncing.then(|| (Pill::Syncing, tr("Syncing...").to_string()));
        offline.into_iter().chain(syncing).chain(connecting.map(|c| (Pill::Connecting, c))).collect()
    }

    /// Desktop's `BrandSegmentControl`: the segments spread across the width, with the selected one highlighted.
    fn segments<'a>(
        &self, labels: impl Iterator<Item = String>, at: usize, msg: impl Fn(usize) -> UiMessage,
    ) -> container::Container<'a, UiMessage> {
        let p = &self.pal;
        let segments = labels.enumerate().flat_map(|(i, label)| {
            let label = txt(label, 11.0).line_height(lh(14.0)).color(p.strong);
            let bg = if i == at { p.chip } else { CLEAR };
            let segment = button(label).padding([2, 8]).style(btn_style([bg; 3], [p.strong; 3], 20.0)).on_press(msg(i));
            [(i > 0).then(|| Space::new().width(Fill).into()), Some(segment.into())].into_iter().flatten()
        });
        container(Row::with_children(segments).spacing(4).align_y(Center)).padding(4).width(Fill).style(fill_box(p.card, 20.0))
    }

    /// Desktop's `getSpaceIcon`.
    fn space_icon(&self, st: &BeeperStore, id: &str) -> El<'static> {
        let p = &self.pal;
        // Desktop's `PlatformIcon`s of its sizes.
        let glyph = |c: char, size: f32| platform(ic(c, size).color(p.strong));
        match id {
            "inbox" => glyph(icon::INBOX, 16.0),
            "archive" => glyph(icon::ARCHIVE, 14.0),
            "reminders" => glyph(icon::SCHEDULE, 14.0),
            "snoozed" => material("moon_stars", 14.0, p.strong),
            "requests" => glyph(icon::EMAIL, 16.0),
            "low_priority" => glyph(icon::LOW_PRIORITY_SPACE, 12.0),
            "scheduled" => glyph(icon::SCHEDULE_SEND, 14.0),
            LABEL_NUDGE => glyph(icon::MAPS_UGC, 16.0),
            _ => match rail_label(st, id) {
                Some(l) => label_icon(l, 20.0, p.strong),
                None => svg(brand_svg(brand_key(&rail_owner(st, id)))).width(20).height(20).into(),
            },
        }
    }
}

pub fn write_rgba_png(path: &std::path::Path, width: u32, height: u32, rgba: &[u8]) {
    let (rgba8, png) = (::image::ExtendedColorType::Rgba8, ::image::ImageFormat::Png);
    ::image::save_buffer_with_format(path, rgba, width, height, rgba8, png).expect("write png");
}

/// Desktop's `StatusPill` toasts.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pill {
    Offline,
    Syncing,
    Connecting,
}

/// "Relaunch app" closed the app; `main` starts it again.
pub static RELAUNCH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The iced executor on the tokio runtime of the caller, so the GUI does not start a second runtime.
struct Executor(tokio::runtime::Handle);

impl iced::Executor for Executor {
    fn new() -> std::io::Result<Self> {
        Ok(Self(tokio::runtime::Handle::current()))
    }

    fn spawn(&self, future: impl std::future::Future<Output = ()> + Send + 'static) {
        drop(self.0.spawn(future));
    }

    fn block_on<T>(&self, future: impl std::future::Future<Output = T>) -> T {
        self.0.block_on(future)
    }

    fn enter<R>(&self, f: impl FnOnce() -> R) -> R {
        let _rt = self.0.enter();
        f()
    }
}

/// Desktop's `app.disableHardwareAcceleration()`: without hardware acceleration the windows draw with the CPU
/// renderer. It sets an environment variable, so call it before the threads that read the environment start, such as
/// the one of [`style::ensure_fonts_loaded`].
pub fn pick_renderer(settings: &beeper_core::models::BeeperSettings) {
    if !settings.on("hwAcceleration") {
        std::env::set_var("ICED_BACKEND", "tiny-skia");
    }
}

/// Runs the GUI on the tokio runtime that the calling thread entered, after [`pick_renderer`].
pub fn run_native_gui(store: SharedStore) -> iced::Result {
    let st = store.read();
    i18n::set(st.settings.pref("appLanguage"));
    if st.settings.on("spellcheck") {
        let custom = st.config.data_dir.join("Custom Dictionary.txt");
        std::thread::spawn(|| spell::load(custom));
    }
    // Only the default data dir registers, so that test and profile launches do not take the links.
    #[cfg(target_os = "linux")]
    if st.config.profile.is_none() && st.config.data_dir == beeper_core::platform::current_desktop_data_dir(None) {
        std::thread::spawn(|| deeplink::register().unwrap_or_else(|e| eprintln!("register beeper:// links: {e}")));
    }
    drop(st);
    // A window that the user is not using redraws for a message only when its frame changes, like Chromium's, which
    // draws nothing without damage.
    iced_winit::set_frame_check(|renderer, step| {
        use iced_renderer::fallback::Renderer::{Primary, Secondary};
        use iced_winit::FrameCheck::{Compare, SetAside};
        match (renderer.downcast_mut::<iced::Renderer>(), step) {
            (Some(Primary(wgpu)), SetAside) => wgpu.set_shown_aside(),
            (Some(Primary(wgpu)), Compare) => wgpu.draws_shown(),
            (Some(Secondary(tiny_skia)), SetAside) => tiny_skia.set_shown_aside(),
            (Some(Secondary(tiny_skia)), Compare) => tiny_skia.draws_shown(),
            (None, _) => false,
        }
    });
    let app = iced::daemon(move || BeeperGuiApp::boot(store.clone()), BeeperGuiApp::update, BeeperGuiApp::view)
        .executor::<Executor>()
        .title(BeeperGuiApp::title)
        .subscription(BeeperGuiApp::subscription)
        .theme(|a: &BeeperGuiApp, _| a.iced_theme())
        .scale_factor(|a: &BeeperGuiApp, _| a.zoom * a.text_scale)
        .style(|a: &BeeperGuiApp, _| iced::theme::Style { background_color: a.pal.window, text_color: a.pal.text })
        .default_font(fw(Weight::Normal));
    app.run()
}

/// Woken once GTK opens to draw the title bars, and whenever GTK's settings change, so that the windows lay out and
/// draw their frames again with the GTK theme and settings, and follow the text scaling.
pub static FRAME_READY: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// GNOME's `text-scaling-factor` on Wayland, as the bits of an `f32`, which Chromium applies to the whole of each
/// window like a zoom, the size of the window included: Desktop's device scale is the screen's times it. On X11 the
/// scale of the window already has it, from `Xft.dpi`.
#[cfg(not(test))]
static TEXT_SCALE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3f80_0000);

// The tests run at once, each on its own thread with its own text scaling, so that a test that changes it changes the
// title bars and windows of no other test.
#[cfg(test)]
thread_local!(static TEXT_SCALE: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) });

/// Takes GNOME's text scaling, at launch and when it changes; the windows follow it once [`FRAME_READY`] wakes them.
pub fn set_text_scale(scale: f32) {
    if scale.is_finite() && scale > 0.0 {
        #[cfg(not(test))]
        TEXT_SCALE.store(scale.to_bits(), std::sync::atomic::Ordering::Relaxed);
        #[cfg(test)]
        TEXT_SCALE.set(scale);
    }
}

/// The window events and the keys that the windows handle themselves.
fn window_events() -> Subscription<UiMessage> {
    iced::event::listen_with(|e, status, id| match e {
        Event::Window(window::Event::Closed) => Some(UiMessage::Window(windows::Msg::Closed(id))),
        Event::Window(window::Event::CloseRequested) => Some(UiMessage::Window(windows::Msg::CloseRequested(id))),
        Event::Window(window::Event::Resized(size)) => Some(UiMessage::Window(windows::Msg::Resized(id, size))),
        Event::Window(window::Event::Moved(_)) => Some(UiMessage::Window(windows::Msg::Moved(id))),
        Event::Window(window::Event::Rescaled(scale)) => Some(UiMessage::Window(windows::Msg::Scale(scale))),
        Event::Window(window::Event::Focused) => Some(UiMessage::Window(windows::Msg::Focused(true))),
        Event::Window(window::Event::Unfocused) => Some(UiMessage::Window(windows::Msg::Focused(false))),
        Event::Window(window::Event::FileHovered(_)) => Some(UiMessage::Composer(composer::Msg::FileHover(id, true))),
        Event::Window(window::Event::FilesHoveredLeft) => Some(UiMessage::Composer(composer::Msg::FileHover(id, false))),
        Event::Window(window::Event::FileDropped(path)) => Some(UiMessage::Composer(composer::Msg::FileDropped(id, path))),
        Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => Some(UiMessage::Modifiers(m)),
        Event::Keyboard(keyboard::Event::KeyPressed { key: Key::Named(Named::Escape), modifiers, .. })
            if status == iced::event::Status::Captured && modifiers.is_empty() =>
        {
            Some(UiMessage::InputEscape(id))
        }
        // A text field pastes itself. The composer sends `Paste` for Desktop's file paste.
        Event::Keyboard(keyboard::Event::KeyPressed { key: Key::Character(c), modifiers, .. })
            if status == iced::event::Status::Captured && modifiers.command() && c.eq_ignore_ascii_case("v") =>
        {
            None
        }
        Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. })
            if modifiers.command()
                || modifiers.control()
                || modifiers.alt()
                || matches!(
                    key,
                    Key::Named(
                        Named::Escape
                            | Named::ArrowUp
                            | Named::ArrowDown
                            | Named::ArrowLeft
                            | Named::ArrowRight
                            | Named::Enter
                            | Named::Tab
                            | Named::Backspace
                    )
                ) =>
        {
            Some(UiMessage::WindowKey(id, key, modifiers))
        }
        Event::Keyboard(keyboard::Event::KeyPressed { text: Some(text), .. })
            if status == iced::event::Status::Ignored && !text.chars().any(char::is_control) =>
        {
            Some(UiMessage::WindowText(id, text.to_string()))
        }
        _ => None,
    })
}

/// [`TEXT_SCALE`].
#[cfg(not(test))]
fn text_scale() -> f32 {
    f32::from_bits(TEXT_SCALE.load(std::sync::atomic::Ordering::Relaxed))
}

#[cfg(test)]
fn text_scale() -> f32 {
    TEXT_SCALE.get()
}

/// People, each with the account to reach them on.
pub type People = Vec<(String, User)>;

/// The accounts of a New Chat contact in rail order, each with the user found on it, or `None` while it resolves.
pub type Networks = Vec<(String, Option<Option<User>>)>;

#[cfg(test)]
mod fuzz;

#[cfg(test)]
mod perf;

#[cfg(all(test, target_os = "linux"))]
mod test_bus;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media_view::{filmstrip, slide};

    /// Desktop's `Checkbox`: a checked box is `--checkbox-style-bg-selected`, an empty one has a 1.5 px
    /// `--checkbox-style-border` ring, in both themes.
    #[test]
    fn checkboxes_take_desktops_colors() {
        use crate::style::{BEEPER_DARK, BEEPER_LIGHT};
        for (p, ring) in [(BEEPER_LIGHT, 255.0 * 0.698), (BEEPER_DARK, 255.0 * 0.302)] {
            let shot = |on| {
                let view = container(checkbox(&p, on)).style(fill_box(p.card, 0.0));
                crate::focus::tests::shot(view.into(), Size::new(16.0, 16.0), "checkbox")
            };
            let (on, off) = (shot(true), shot(false));
            let k = on.width() / 16;
            assert_eq!(on.get_pixel(3 * k, 8 * k).0[..3], [0x0d, 0x4f, 0xfb]);
            let edge = (0..8 * k).map(|x| off.get_pixel(x, 8 * k).0[0]);
            let edge = if p.card == BEEPER_LIGHT.card { edge.min() } else { edge.max() }.unwrap();
            assert!((f32::from(edge) - ring).abs() < 3.0, "the ring is {edge}, not {ring}");
        }
    }

    /// A paste whose clipboard arboard cannot reach, as on Wayland without Xwayland, or that has no image, pastes
    /// the text through iced's clipboard instead of failing with "Could not read the clipboard".
    #[test]
    fn a_paste_without_arboard_pastes_the_text() {
        let unreachable = arboard::Error::Unknown { description: "X11 server connection timed out because it was unreachable".into() };
        assert!(paste_text_instead(&unreachable));
        assert!(paste_text_instead(&arboard::Error::ContentNotAvailable), "a text has no image");
        assert!(paste_text_instead(&arboard::Error::ClipboardNotSupported));
        assert!(!paste_text_instead(&arboard::Error::ConversionFailure), "an image that does not decode is an error");
    }

    #[test]
    fn gui_tasks_run_on_the_runtime_of_the_caller() {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).build().expect("build a runtime");
        let _rt = rt.enter();
        let executor = <Executor as iced::Executor>::new().expect("an executor on the entered runtime");
        let (tx, rx) = std::sync::mpsc::channel();
        iced::Executor::spawn(&executor, async move {
            tx.send(tokio::runtime::Handle::current().metrics().num_workers()).expect("the test waits");
        });
        assert_eq!(rx.recv().expect("the task runs"), 1);
    }

    /// Chromium's `CalculateMenuBounds` of a root context menu: below the cursor, else above it, and back inside at the
    /// right edge rather than to the left of the cursor.
    #[test]
    fn context_menus_open_like_chromium() {
        let area = Size::new(1200.0, 800.0);
        let (menu, tall) = (Size::new(233.0, 400.0), Size::new(233.0, 700.0));
        assert_eq!(menu_spot(Point::new(100.0, 100.0), menu, area), Point::new(100.0, 100.0), "below the cursor");
        assert_eq!(menu_spot(Point::new(100.0, 590.0), menu, area), Point::new(100.0, 190.0), "above, ending at it");
        assert_eq!(menu_spot(Point::new(100.0, 300.0), tall, area), Point::new(100.0, 100.0), "moved up when neither fits");
        assert_eq!(menu_spot(Point::new(1100.0, 100.0), menu, area), Point::new(967.0, 100.0), "kept at the right edge");
    }

    /// `Find` gives a container's bounds on the screen: a select 300 px down a scrollable scrolled by 250 px is 50 px
    /// down, where its menu opens.
    #[test]
    fn find_takes_the_scroll_off() {
        use iced::advanced::widget::operation::scrollable::{scroll_to, AbsoluteOffset};
        let target = container(Space::new().width(10).height(10)).id("target");
        let content = iced::widget::column![Space::new().height(300), target, Space::new().height(1000)];
        let view: El = scrollable(content).id("scroll").height(200).into();
        let renderer = <iced::Renderer as iced::advanced::renderer::Headless>::new(iced::Font::DEFAULT, Pixels(13.0), Some("tiny-skia"));
        let mut renderer = iced::futures::executor::block_on(renderer).expect("a headless renderer");
        let mut ui = iced_runtime::UserInterface::build(view, Size::new(100.0, 200.0), Default::default(), &mut renderer);
        let offset = AbsoluteOffset { x: None, y: Some(250.0) };
        ui.operate(&renderer, &mut scroll_to::<()>("scroll".into(), offset));
        let mut find = Find::new("target");
        ui.operate(&renderer, &mut iced::advanced::widget::operation::black_box(&mut find));
        assert_eq!(find.found, Some(Rectangle::new(Point::new(0.0, 50.0), Size::new(10.0, 10.0))));
    }

    #[test]
    fn ease_out_quint_matches_css() {
        assert!(ease_out_quint(0.0).abs() < 1e-3 && (ease_out_quint(1.0) - 1.0).abs() < 1e-3);
        assert!((ease_out_quint(0.5) - 0.963).abs() < 5e-3);
    }

    #[test]
    fn app_icon_is_the_desktop_linux_icon() {
        let icon = ::image::load_from_memory(include_bytes!("../assets/icon.png")).unwrap().into_rgba8();
        assert_eq!(icon.dimensions(), (512, 512));
        assert_eq!(icon.get_pixel(256, 256).0, [59, 82, 245, 255], "the blue Beeper B");
    }

    #[test]
    fn window_and_menu_sizes_match_desktop() {
        let min = BeeperGuiApp::window_settings(Size::new(1200.0, 800.0)).min_size;
        assert_eq!(min, Some(Size::new(330.0, 400.0)), "main-entry `minWidth` and `minHeight`");
        assert!((menu_pitch() - 26.2).abs() < 1e-4, "a 24.2 px `.menu-item` and its collapsed 2 px margin");
    }

    #[test]
    fn gif_frames_play_with_browser_delays() {
        let mut bytes = Vec::new();
        let frames = [50, 0].map(|ms| {
            let px = ::image::RgbaImage::new(2, 2);
            ::image::Frame::from_parts(px, 0, 0, ::image::Delay::from_numer_denom_ms(ms, 1))
        });
        ::image::codecs::gif::GifEncoder::new(&mut bytes).encode_frames(frames).unwrap();
        let frames = decode_media(bytes).unwrap();
        assert_eq!(frames.iter().map(|f| f.1).collect::<Vec<_>>(), [50, 100]);
        assert_eq!(anim::frame(&frames, 60), (&frames[1].0, 90));
        assert_eq!(anim::frame(&frames, 160), (&frames[0].0, 40));
        let mut png = std::io::Cursor::new(Vec::new());
        ::image::RgbaImage::new(3, 2).write_to(&mut png, ::image::ImageFormat::Png).unwrap();
        let still = decode_media(png.into_inner()).unwrap();
        assert!(matches!(still[..], [(image::Handle::Rgba { width: 3, height: 2, .. }, 0)]), "a still is decoded");
        assert!(decode_media(b"\x89PNG".to_vec()).is_err(), "a broken still fails to load");
    }

    /// A video that plays as a GIF decodes to at most 15 frames a second, at most 320 px on its long side.
    #[test]
    fn video_gifs_decode_to_frames() {
        let path = beeper_core::testing::temp_dir("video-gif").join("clip.mp4");
        let lavfi = ["-f", "lavfi", "-i", "testsrc=size=640x360:rate=30", "-t", "1", "-pix_fmt", "yuv420p", "-y"];
        assert!(std::process::Command::new("ffmpeg").args(lavfi).arg(&path).output().unwrap().status.success());
        let frames = crate::media_view::decode_loop(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(frames.len(), 15, "15 frames for one second");
        assert!(matches!(frames[0], (image::Handle::Rgba { width: 320, height: 180, .. }, 66)));
        assert!(crate::media_view::decode_loop(b"not a video").is_err());
    }

    #[test]
    fn copy_text_matches_desktop() {
        let mut m: Message = serde_json::from_value(serde_json::json!({
            "id": "m", "accountID": "a", "chatID": "c", "senderID": "s", "sortKey": "1",
            "timestamp": "2026-01-02T03:04:05Z", "text": "see https://a.b", "attachments": [{ "type": "img" }],
            "links": [{ "url": "https://a.b", "title": "" }, { "url": "https://c.d", "title": "" }],
        }))
        .expect("message JSON");
        assert_eq!(copy_text(&m, false, false), "🖼 [Picture] see https://a.b\nhttps://c.d");
        m.sender_name = Some("Jo".into());
        let stamped = copy_text(&m, true, false);
        assert!(stamped.starts_with('[') && stamped.ends_with("] Jo: 🖼 [Picture] see https://a.b\nhttps://c.d"));
        let r = |id: &str, key: &str| serde_json::json!({ "id": id, "participantID": id, "reactionKey": key });
        m.reactions = serde_json::from_value(serde_json::json!([r("1", "👍"), r("2", "❤️"), r("3", "👍")])).unwrap();
        assert_eq!(copy_text(&m, false, false), "🖼 [Picture] see https://a.b\nhttps://c.d");
        assert_eq!(copy_text(&m, false, true), "Jo: 🖼 [Picture] see https://a.b\nhttps://c.d\n(👍 2 · ❤️ 1)");
    }

    #[test]
    fn downloads_name_like_desktop() {
        assert_eq!([0, 1000, 1536, 1 << 20, 5_000_000].map(human_size), ["0 B", "1000 B", "1.5 KB", "1 MB", "4.8 MB"]);
        let dir = beeper_core::testing::temp_dir("unused-path");
        assert_eq!(unused_path(&dir, "a.png"), dir.join("a.png"));
        std::fs::write(dir.join("a.png"), b"").unwrap();
        assert_eq!(unused_path(&dir, "a.png"), dir.join("a (1).png"));
        assert_eq!(unused_path(&dir, ".env"), dir.join(".env"));
    }

    #[test]
    fn duration_options_have_units() {
        let options = prefs::all().filter_map(|(_, r)| match r.control {
            prefs::Control::Select(options, _) => Some(options),
            _ => None,
        });
        let durations = options.flatten().filter_map(|o| o.split_once(' ')).filter(|(n, _)| n.parse::<usize>().is_ok());
        let labels: Vec<String> = durations.map(|(n, unit)| duration(n.parse().unwrap(), unit)).collect();
        assert!(labels.contains(&"0 seconds (disabled)".to_string()) && labels.contains(&"1 year".to_string()));
    }

    #[test]
    fn chat_list_tags_match_desktop() {
        let a = |t: &str, f: &str, mime: &str| Attachment {
            attachment_type: t.into(),
            file_name: Some(f.into()),
            mime_type: Some(mime.into()),
            duration: Some(65.0),
            ..Attachment::default()
        };
        let tag = |v: &[Attachment]| crate::chat_list::media_tag(v).map(|(i, l, d)| (i, l, d.map(|d| d.0)));
        let voice = Attachment { is_voice_note: Some(true), ..a("audio", "v.ogg", "audio/ogg") };
        assert_eq!(tag(&[voice]), Some((2, "Voice Note", Some("01:05".into()))));
        assert_eq!(tag(&[a("video", "c.mp4", "video/mp4")]), Some((1, "Video", Some("01:05".into()))));
        assert_eq!(tag(&[a("unknown", "12.abc.Ann.vcf", "")]), Some((4, "Contact", Some("Ann".into()))));
        assert_eq!(tag(&[a("unknown", "d.zip", "")]).map(|t| t.1), Some("ZIP"));
        assert_eq!(tag(&[a("unknown", "d.pdf", "application/pdf")]).map(|t| t.1), Some("Document"));
        assert_eq!(tag(&[a("img", "", ""), a("img", "", "")]), Some((8, "Media", None)));
    }

    #[test]
    fn media_window_formats_like_desktop() {
        assert_eq!([file_kind(Some("application/pdf")), file_kind(Some("audio/ogg")), file_kind(None)], ["PDF", "Audio", "File"]);
        let size = Size::new(540.0, 720.0);
        assert_eq!([0, 9, 29].map(|at| filmstrip(&size, at, 30, None)), [(0, 10), (4, 14), (20, 30)]);
        assert_eq!(filmstrip(&size, 1, 3, None), (0, 3));
        assert_eq!([Some(2), Some(25)].map(|from| filmstrip(&size, 0, 30, from)), [(2, 12), (20, 30)], "a scroll");
        assert_eq!(medium_date(20_743), "Oct 17, 2026");
        let widths = [50.0, 40.0, 30.0];
        let round = |(x, w): (f32, f32)| (x.round(), w.round());
        assert_eq!([0.0, 1.0, 2.0].map(|t| round(slide(&widths, (0, 2), t))), [(0.0, 50.0), (98.0, 30.0), (98.0, 30.0)]);
        let (x, w) = slide(&widths, (0, 2), 0.5);
        assert!(x > 49.0 && w < 40.0, "the highlight is past the middle at half the time: {x} {w}");
    }
}
