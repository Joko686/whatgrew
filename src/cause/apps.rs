//! Desktop programs: browsers, editors, games, chat, models and synced folders.

use super::{Cause, Rule, cause, folder};

const CHROME: Cause = cause(
    "Chrome cache",
    "Files of web pages kept by Chrome, cleared under Delete browsing data, after which pages \
     load slower once.",
);
const EDGE: Cause = cause(
    "Edge cache",
    "Files of web pages kept by Edge, cleared under Clear browsing data, after which pages load \
     slower once.",
);
const FIREFOX: Cause = cause(
    "Firefox cache",
    "Files of web pages kept by Firefox, cleared under Settings > Privacy & Security, after which \
     pages load slower once.",
);
const BRAVE: Cause = cause(
    "Brave cache",
    "Files of web pages kept by Brave, cleared under Delete browsing data, after which pages load \
     slower once.",
);
const SAFARI: Cause = cause(
    "Safari cache",
    "Files of web pages kept by Safari, cleared by Empty Caches in its Develop menu, after which \
     pages load slower once.",
);
const VSCODE_EXTENSIONS: Cause = cause(
    "VS Code extensions",
    "Extensions of VS Code, uninstalled one at a time in its Extensions view.",
);
const VSCODE_CACHE: Cause =
    cause("VS Code cache", "Files cached by VS Code, which it creates again when needed.");
const VSCODE_WORKSPACES: Cause = cause(
    "VS Code workspace data",
    "State that VS Code and its extensions keep for each project, which is lost for a project if \
     removed.",
);
const VSCODE_SERVER: Cause = cause(
    "VS Code server",
    "The server VS Code installs for remote work, removed by its Uninstall VS Code Server from \
     Host command and installed again on the next connection.",
);
const JETBRAINS: Cause = cause(
    "JetBrains caches",
    "Caches and indexes of JetBrains IDEs, where Help > Delete Leftover IDE Directories removes \
     those of old versions.",
);
const TEAMS: Cause = cause(
    "Teams cache",
    "Files cached by Microsoft Teams, cleared by resetting the app, after which you may have to \
     sign in again.",
);
const SLACK: Cause = cause(
    "Slack cache",
    "Files cached by Slack, cleared under Help > Troubleshooting > Clear Cache and Restart.",
);
const DISCORD: Cause =
    cause("Discord cache", "Files cached by Discord, which it downloads again when needed.");
const SPOTIFY: Cause = cause(
    "Spotify cache",
    "Music cached and downloaded by Spotify, managed under Storage in its settings, where removed \
     downloads must be downloaded again.",
);
const STEAM_GAMES: Cause = cause(
    "Steam games",
    "Games installed by Steam, uninstalled in the Steam library, where saves that are not in the \
     cloud may be lost.",
);
const STEAM_SHADERS: Cause = cause(
    "Steam shader cache",
    "Prepared shaders, controlled by Shader Pre-Caching in Steam's settings and built again when \
     needed.",
);
const STEAM_DOWNLOADS: Cause = cause(
    "Steam downloads",
    "Games and updates that Steam is downloading, managed on its Downloads page.",
);
const STEAM_WORKSHOP: Cause = cause(
    "Steam Workshop items",
    "Mods and other items from the Steam Workshop, removed by unsubscribing from them in Steam.",
);
const EPIC: Cause = cause(
    "Epic games",
    "Games installed by the Epic Games Launcher, uninstalled in its library, where saves that are \
     not in the cloud may be lost.",
);
const OLLAMA: Cause = cause(
    "Ollama models",
    "Language models pulled by Ollama, removed by `ollama rm` and downloaded again if needed.",
);
const HUGGING_FACE: Cause = cause(
    "Hugging Face cache",
    "Models and datasets downloaded from Hugging Face, removed by `hf cache rm` or \
     `hf cache prune` and downloaded again if needed.",
);
const ONEDRIVE: Cause = cause(
    "OneDrive files",
    "Files synced with OneDrive, where Free up space keeps them only online, while deleting one \
     deletes it everywhere.",
);
const DROPBOX: Cause = cause(
    "Dropbox files",
    "Files synced with Dropbox, where Make online-only frees the space, while deleting one \
     deletes it everywhere.",
);
const ICLOUD: Cause = cause(
    "iCloud Drive files",
    "Files of iCloud Drive, where Remove Download or Optimize Mac Storage frees space, while \
     deleting one deletes it everywhere.",
);
const PHONE_BACKUPS: Cause = cause(
    "iPhone backups",
    "Backups of iPhones and iPads, managed in Finder, iTunes or the Apple Devices app, where a \
     deleted backup cannot be restored.",
);

pub(super) const RULES: &[Rule] = &[
    folder(
        "google/chrome/user data/*/cache",
        CHROME,
        "C:/Users/demo/AppData/Local/Google/Chrome/User Data/Default/Cache",
    ),
    folder(
        "google/chrome/user data/*/code cache",
        CHROME,
        "C:/Users/demo/AppData/Local/Google/Chrome/User Data/Default/Code Cache",
    ),
    folder("library/caches/google/chrome", CHROME, "/Users/demo/Library/Caches/Google/Chrome"),
    folder(".cache/google-chrome", CHROME, "/home/demo/.cache/google-chrome"),
    folder(
        "microsoft/edge/user data/*/cache",
        EDGE,
        "C:/Users/demo/AppData/Local/Microsoft/Edge/User Data/Default/Cache",
    ),
    folder(
        "microsoft/edge/user data/*/code cache",
        EDGE,
        "C:/Users/demo/AppData/Local/Microsoft/Edge/User Data/Default/Code Cache",
    ),
    folder("library/caches/microsoft edge", EDGE, "/Users/demo/Library/Caches/Microsoft Edge"),
    folder(".cache/microsoft-edge", EDGE, "/home/demo/.cache/microsoft-edge"),
    folder(
        "mozilla/firefox/profiles/*/cache2",
        FIREFOX,
        "C:/Users/demo/AppData/Local/Mozilla/Firefox/Profiles/x.default/cache2",
    ),
    folder("library/caches/firefox", FIREFOX, "/Users/demo/Library/Caches/Firefox"),
    folder(".cache/mozilla/firefox", FIREFOX, "/home/demo/.cache/mozilla/firefox"),
    folder(
        "bravesoftware/brave-browser/user data/*/cache",
        BRAVE,
        "C:/Users/demo/AppData/Local/BraveSoftware/Brave-Browser/User Data/Default/Cache",
    ),
    folder("library/caches/bravesoftware", BRAVE, "/Users/demo/Library/Caches/BraveSoftware"),
    folder(".cache/bravesoftware", BRAVE, "/home/demo/.cache/BraveSoftware"),
    folder(
        "library/caches/com.apple.safari",
        SAFARI,
        "/Users/demo/Library/Caches/com.apple.Safari",
    ),
    folder(".vscode/extensions", VSCODE_EXTENSIONS, "/home/demo/.vscode/extensions"),
    folder("code/cacheddata", VSCODE_CACHE, "C:/Users/demo/AppData/Roaming/Code/CachedData"),
    folder(
        "code/cachedextensionvsixs",
        VSCODE_CACHE,
        "/home/demo/.config/Code/CachedExtensionVSIXs",
    ),
    folder(
        "code/user/workspacestorage",
        VSCODE_WORKSPACES,
        "/home/demo/.config/Code/User/workspaceStorage",
    ),
    folder(".vscode-server", VSCODE_SERVER, "/home/demo/.vscode-server"),
    folder(
        "appdata/local/jetbrains/*/caches",
        JETBRAINS,
        "C:/Users/demo/AppData/Local/JetBrains/IdeaIC2026.2/caches",
    ),
    folder(
        "appdata/local/jetbrains/*/index",
        JETBRAINS,
        "C:/Users/demo/AppData/Local/JetBrains/IdeaIC2026.2/index",
    ),
    folder("library/caches/jetbrains", JETBRAINS, "/Users/demo/Library/Caches/JetBrains"),
    folder(".cache/jetbrains", JETBRAINS, "/home/demo/.cache/JetBrains"),
    folder(
        "appdata/local/packages/msteams_8wekyb3d8bbwe/localcache",
        TEAMS,
        "C:/Users/demo/AppData/Local/Packages/MSTeams_8wekyb3d8bbwe/LocalCache",
    ),
    folder(
        "appdata/roaming/microsoft/teams/cache",
        TEAMS,
        "C:/Users/demo/AppData/Roaming/Microsoft/Teams/Cache",
    ),
    folder(
        "library/containers/com.microsoft.teams2/data/library/caches",
        TEAMS,
        "/Users/demo/Library/Containers/com.microsoft.teams2/Data/Library/Caches",
    ),
    folder("appdata/roaming/slack/cache", SLACK, "C:/Users/demo/AppData/Roaming/Slack/Cache"),
    folder(
        "library/application support/slack/cache",
        SLACK,
        "/Users/demo/Library/Application Support/Slack/Cache",
    ),
    folder(".config/slack/cache", SLACK, "/home/demo/.config/Slack/Cache"),
    folder("appdata/roaming/discord/cache", DISCORD, "C:/Users/demo/AppData/Roaming/discord/Cache"),
    folder(
        "library/application support/discord/cache",
        DISCORD,
        "/Users/demo/Library/Application Support/discord/Cache",
    ),
    folder(".config/discord/cache", DISCORD, "/home/demo/.config/discord/Cache"),
    folder("appdata/local/spotify/storage", SPOTIFY, "C:/Users/demo/AppData/Local/Spotify/Storage"),
    folder("appdata/local/spotify/data", SPOTIFY, "C:/Users/demo/AppData/Local/Spotify/Data"),
    folder(
        "library/caches/com.spotify.client",
        SPOTIFY,
        "/Users/demo/Library/Caches/com.spotify.client",
    ),
    folder(".cache/spotify", SPOTIFY, "/home/demo/.cache/spotify"),
    folder("steamapps/common", STEAM_GAMES, "D:/SteamLibrary/steamapps/common"),
    folder("steamapps/shadercache", STEAM_SHADERS, "D:/SteamLibrary/steamapps/shadercache"),
    folder("steamapps/downloading", STEAM_DOWNLOADS, "D:/SteamLibrary/steamapps/downloading"),
    folder("steamapps/workshop", STEAM_WORKSHOP, "D:/SteamLibrary/steamapps/workshop"),
    folder("program files/epic games", EPIC, "C:/Program Files/Epic Games"),
    folder("users/shared/epic games", EPIC, "/Users/Shared/Epic Games"),
    folder(".ollama/models", OLLAMA, "/home/demo/.ollama/models"),
    folder(".cache/huggingface", HUGGING_FACE, "/home/demo/.cache/huggingface"),
    folder("users/*/onedrive", ONEDRIVE, "C:/Users/demo/OneDrive"),
    // Work and school accounts add the organisation to the folder name.
    folder("users/*/onedrive - *", ONEDRIVE, "C:/Users/demo/OneDrive - Example"),
    folder(
        "library/cloudstorage/onedrive*",
        ONEDRIVE,
        "/Users/demo/Library/CloudStorage/OneDrive-Personal",
    ),
    folder("users/*/dropbox", DROPBOX, "C:/Users/demo/Dropbox"),
    folder("home/*/dropbox", DROPBOX, "/home/demo/Dropbox"),
    folder("library/cloudstorage/dropbox", DROPBOX, "/Users/demo/Library/CloudStorage/Dropbox"),
    folder("library/mobile documents", ICLOUD, "/Users/demo/Library/Mobile Documents"),
    folder("users/*/iclouddrive", ICLOUD, "C:/Users/demo/iCloudDrive"),
    folder(
        "apple computer/mobilesync/backup",
        PHONE_BACKUPS,
        "C:/Users/demo/AppData/Roaming/Apple Computer/MobileSync/Backup",
    ),
    folder(
        "users/*/apple/mobilesync/backup",
        PHONE_BACKUPS,
        "C:/Users/demo/Apple/MobileSync/Backup",
    ),
    folder(
        "library/application support/mobilesync/backup",
        PHONE_BACKUPS,
        "/Users/demo/Library/Application Support/MobileSync/Backup",
    ),
];

#[cfg(test)]
mod tests {
    use crate::cause::tests::check;

    #[test]
    fn application_paths() {
        check(&[
            (
                "C:/Users/demo/AppData/Local/Google/Chrome/User Data/Profile 1/Cache/Cache_Data",
                Some("Chrome cache"),
            ),
            ("/home/demo/.ollama/models/blobs", Some("Ollama models")),
            ("D:/SteamLibrary/steamapps/common/Game/data.pak!", Some("Steam games")),
            ("C:/Users/demo/onedrive - Example/video.mp4!", Some("OneDrive files")),
            // Near misses: profiles hold more than caches, and plain names prove nothing.
            ("C:/Users/demo/AppData/Local/Google/Chrome/User Data/Default", None),
            ("C:/Users/demo/AppData/Roaming/Code", None),
            ("C:/Users/demo/AppData/Local/JetBrains/Toolbox", None),
            ("/srv/dropbox", None),
            ("/home/demo/Cache", None),
            ("/Users/demo/Library/Application Support", None),
        ]);
    }
}
