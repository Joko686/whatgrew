//! What the operating system and its package managers put on the disk.

use super::{Cause, Rule, cause, file, folder};

const WINDOWS_UPDATES: Cause = cause(
    "Windows updates",
    "Update files downloaded by Windows, cleared under Settings > System > Storage > Temporary \
     files.",
);
const WINSXS: Cause = cause(
    "Windows component store",
    "Parts of Windows and its updates, trimmed by `Dism /Online /Cleanup-Image \
     /StartComponentCleanup`, which drops replaced versions for good.",
);
const WINDOWS_OLD: Cause = cause(
    "old Windows install",
    "The previous Windows installation, removed under Settings > System > Storage > Temporary \
     files, after which you cannot go back to it.",
);
const PAGE_FILE: Cause = cause(
    "Windows page file",
    "Memory that Windows moved to disk, sized under the virtual memory settings in System \
     Properties.",
);
const SWAP_FILE_WINDOWS: Cause = cause(
    "Windows swap file",
    "Memory of suspended apps, managed by Windows together with the page file under the virtual \
     memory settings.",
);
const HIBERNATION: Cause = cause(
    "hibernation file",
    "Memory saved for hibernation, removed by `powercfg /hibernate off`, which also loses \
     hibernation and fast startup.",
);
const SWAP_LINUX: Cause = cause(
    "swap file",
    "Memory that Linux can move to disk, turned off with `swapoff` and configured in /etc/fstab, \
     which leaves less room when memory runs short.",
);
const SWAP_MAC: Cause = cause(
    "macOS swap files",
    "Memory that macOS moved to disk, managed by macOS and usually freed by a restart.",
);
const CRASH_DUMPS: Cause = cause(
    "crash dumps",
    "Records of crashes, needed only to find their cause, whose size and number the crash \
     reporting settings of the system control.",
);
const TEMP_WINDOWS: Cause = cause(
    "temporary files",
    "Scratch files of programs, cleared by Storage Sense or under Settings > System > Storage > \
     Temporary files.",
);
const TEMP_UNIX: Cause = cause(
    "temporary files",
    "Scratch files of programs, which the system clears by its own rules, on many Linux systems \
     set in the `systemd-tmpfiles` configuration.",
);
const RECYCLE_BIN: Cause = cause(
    "Recycle Bin",
    "Deleted files kept for restoring, freed by Empty Recycle Bin, after which they are gone.",
);
const TRASH: Cause = cause(
    "Trash",
    "Deleted files kept for restoring, freed by emptying the Trash, after which they are gone.",
);
const APT: Cause = cause(
    "apt package cache",
    "Packages downloaded by apt, cleared with `apt clean` and downloaded again if needed.",
);
const PACMAN: Cause = cause(
    "pacman package cache",
    "Packages downloaded by pacman, trimmed with `paccache -r`, which leaves fewer old versions \
     to downgrade to.",
);
const DNF: Cause = cause(
    "dnf cache",
    "Downloads kept by dnf, cleared with `dnf clean packages` and downloaded again if needed.",
);
const JOURNAL: Cause = cause(
    "systemd journal",
    "System logs, limited by `journalctl --vacuum-size=500M`, which loses the oldest entries.",
);
const SNAP: Cause = cause(
    "snap packages",
    "Installed snaps and their older revisions, where `snap set system refresh.retain=2` keeps \
     fewer and `snap remove` uninstalls.",
);
const FLATPAK: Cause = cause(
    "Flatpak apps",
    "Apps and runtimes installed by Flatpak, where `flatpak uninstall --unused` removes runtimes \
     that no app needs.",
);
const FLATPAK_DATA: Cause = cause(
    "Flatpak app data",
    "Settings and files of Flatpak apps, removed with an app by `flatpak uninstall \
     --delete-data`, which loses them.",
);
const TIME_MACHINE: Cause = cause(
    "Time Machine local data",
    "Local Time Machine backups of older macOS versions, which macOS removes itself when it needs \
     the space.",
);

pub(super) const RULES: &[Rule] = &[
    folder(
        "*:/windows/softwaredistribution/download",
        WINDOWS_UPDATES,
        "C:/Windows/SoftwareDistribution/Download",
    ),
    folder("*:/windows/winsxs", WINSXS, "C:/Windows/WinSxS"),
    folder("*:/windows.old", WINDOWS_OLD, "C:/Windows.old"),
    file("*:/pagefile.sys", PAGE_FILE, "C:/pagefile.sys"),
    file("*:/swapfile.sys", SWAP_FILE_WINDOWS, "C:/swapfile.sys"),
    file("*:/hiberfil.sys", HIBERNATION, "C:/hiberfil.sys"),
    file("/swapfile", SWAP_LINUX, "/swapfile"),
    file("/swap.img", SWAP_LINUX, "/swap.img"),
    folder("/private/var/vm", SWAP_MAC, "/private/var/vm"),
    folder("appdata/local/crashdumps", CRASH_DUMPS, "C:/Users/demo/AppData/Local/CrashDumps"),
    folder("*:/windows/minidump", CRASH_DUMPS, "C:/Windows/Minidump"),
    folder("*:/windows/livekernelreports", CRASH_DUMPS, "C:/Windows/LiveKernelReports"),
    file("*:/windows/memory.dmp", CRASH_DUMPS, "C:/Windows/MEMORY.DMP"),
    folder("var/lib/systemd/coredump", CRASH_DUMPS, "/var/lib/systemd/coredump"),
    folder("/var/crash", CRASH_DUMPS, "/var/crash"),
    folder(
        "library/logs/diagnosticreports",
        CRASH_DUMPS,
        "/Users/demo/Library/Logs/DiagnosticReports",
    ),
    folder("appdata/local/temp", TEMP_WINDOWS, "C:/Users/demo/AppData/Local/Temp"),
    folder("*:/windows/temp", TEMP_WINDOWS, "C:/Windows/Temp"),
    folder("/tmp", TEMP_UNIX, "/tmp"),
    folder("/var/tmp", TEMP_UNIX, "/var/tmp"),
    folder("/private/tmp", TEMP_UNIX, "/private/tmp"),
    folder("/private/var/folders", TEMP_UNIX, "/private/var/folders"),
    folder("$recycle.bin", RECYCLE_BIN, "C:/$Recycle.Bin"),
    folder(".trash", TRASH, "/Users/demo/.Trash"),
    folder(".trashes", TRASH, "/Volumes/usb/.Trashes"),
    folder(".trash-*", TRASH, "/media/usb/.Trash-1000"),
    folder(".local/share/trash", TRASH, "/home/demo/.local/share/Trash"),
    folder("var/cache/apt", APT, "/var/cache/apt"),
    folder("var/cache/pacman/pkg", PACMAN, "/var/cache/pacman/pkg"),
    folder("var/cache/dnf", DNF, "/var/cache/dnf"),
    folder("var/cache/libdnf5", DNF, "/var/cache/libdnf5"),
    folder("var/log/journal", JOURNAL, "/var/log/journal"),
    folder("var/lib/snapd/snaps", SNAP, "/var/lib/snapd/snaps"),
    folder("var/lib/flatpak", FLATPAK, "/var/lib/flatpak"),
    folder(".local/share/flatpak", FLATPAK, "/home/demo/.local/share/flatpak"),
    folder("home/*/.var/app", FLATPAK_DATA, "/home/demo/.var/app"),
    folder("/.mobilebackups", TIME_MACHINE, "/.MobileBackups"),
];

#[cfg(test)]
mod tests {
    use crate::cause::tests::check;

    #[test]
    fn system_paths() {
        check(&[
            ("C:/WINDOWS/softwaredistribution/Download/abc", Some("Windows updates")),
            ("C:/hiberfil.sys!", Some("hibernation file")),
            // Inside the old installation, the advice for the running one would be wrong.
            ("C:/Windows.old/Windows/WinSxS", Some("old Windows install")),
            ("D:/$RECYCLE.BIN/S-1-5-21/x.iso!", Some("Recycle Bin")),
            ("/tmp/build", Some("temporary files")),
            ("/Users/demo/.Trash/old.zip!", Some("Trash")),
            // Near misses: the same names elsewhere.
            ("/home/demo/app/tmp", None),
            ("C:/tmp", None),
            ("C:/dev/Windows/Temp", None),
            ("C:/backup/pagefile.sys!", None),
            ("C:/pagefile.sys", None),
            ("/home/demo/swapfile!", None),
            ("C:/Windows", None),
            ("C:/Windows/SoftwareDistribution", None),
            ("/var/cache", None),
            ("/var/log", None),
        ]);
    }
}
