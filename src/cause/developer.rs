//! Package managers, build tools and other things developers install.

use super::{Cause, Rule, cause, folder};

const NODE_MODULES: Cause = cause(
    "npm packages",
    "Packages installed for one JavaScript project, which `npm prune` trims to what the project \
     still asks for and `npm install` brings back after removal.",
);
const PNPM_LINKS: Cause = cause(
    "pnpm packages",
    "Packages pnpm linked into one project, which `pnpm prune` trims to what the project still \
     asks for.",
);
const NPM_CACHE: Cause = cause(
    "npm cache",
    "Downloads kept by npm, cleared with `npm cache clean --force` at the price of downloading \
     again.",
);
const PNPM_STORE: Cause = cause(
    "pnpm store",
    "Packages shared by all pnpm projects, where `pnpm store prune` removes the ones no project \
     uses.",
);
const YARN_CACHE: Cause = cause(
    "Yarn cache",
    "Packages kept by Yarn, cleared with `yarn cache clean` at the price of downloading again.",
);
const CARGO_REGISTRY: Cause = cause(
    "cargo registry",
    "Crates downloaded by Cargo, which removes long unused ones itself as set by \
     `cache.auto-clean-frequency`.",
);
const CARGO_GIT: Cause = cause(
    "cargo git checkouts",
    "Git dependencies fetched by Cargo, which removes long unused ones itself as set by \
     `cache.auto-clean-frequency`.",
);
const CARGO_TARGET: Cause = cause(
    "Rust build output",
    "Compiled files of a Rust project, removed by `cargo clean` at the price of a full rebuild.",
);
const PIP_CACHE: Cause = cause(
    "pip cache",
    "Downloads and wheels kept by pip, cleared with `pip cache purge` at the price of downloading \
     or building again.",
);
const UV_CACHE: Cause = cause(
    "uv cache",
    "Packages kept by uv, where `uv cache prune` removes unused entries and `uv cache clean` \
     removes all.",
);
const CONDA_PACKAGES: Cause = cause(
    "conda packages",
    "Package downloads shared by conda environments, cleared with `conda clean --all`.",
);
const CONDA_ENVS: Cause = cause(
    "conda environments",
    "Python environments made with conda, removed one at a time by `conda env remove`, which \
     loses what was installed in them.",
);
const PYTHON_ENV: Cause = cause(
    "Python virtual env",
    "Packages installed for one Python project, which `pip uninstall` removes one at a time and which are lost with the environment.",
);
const SITE_PACKAGES: Cause = cause(
    "Python packages",
    "Packages installed into a Python, which `pip uninstall` removes one at a time.",
);
const GRADLE: Cause = cause(
    "Gradle cache",
    "Downloads and build caches of Gradle, which removes unused entries itself after a time set \
     in an init script.",
);
const MAVEN: Cause = cause(
    "Maven repository",
    "Libraries downloaded by Maven, where `mvn dependency:purge-local-repository -DreResolve=false` removes those of one project.",
);
const GO_MODULES: Cause = cause(
    "Go modules",
    "Sources of Go dependencies, cleared with `go clean -modcache` at the price of downloading \
     again.",
);
const GO_BUILD: Cause = cause(
    "Go build cache",
    "Compiled packages kept by Go, cleared with `go clean -cache` at the price of slower builds.",
);
const NUGET: Cause = cause(
    "NuGet packages",
    "Packages restored for .NET projects, cleared with `dotnet nuget locals all --clear` and \
     downloaded again on the next restore.",
);
const ANDROID_SDK: Cause = cause(
    "Android SDK",
    "Android build tools and platforms, uninstalled one at a time in the SDK Manager of Android \
     Studio.",
);
const ANDROID_IMAGES: Cause = cause(
    "Android system images",
    "System images for the Android emulator, uninstalled in the SDK Manager of Android Studio.",
);
const ANDROID_AVD: Cause = cause(
    "Android emulators",
    "Virtual Android devices, wiped or deleted in the Device Manager of Android Studio, which \
     loses the data inside them.",
);
const DERIVED_DATA: Cause = cause(
    "Xcode build data",
    "Build output and indexes of Xcode, where Product > Clean Build Folder clears the build output of a project until the next build.",
);
const XCODE_ARCHIVES: Cause = cause(
    "Xcode archives",
    "Archived app builds, deleted in the Xcode Organizer, which loses the symbols needed to read \
     crash reports of those builds.",
);
const DEVICE_SUPPORT: Cause = cause(
    "Xcode device support",
    "Debug symbols copied from connected devices, listed by Xcode version and copied again when \
     such a device is connected.",
);
const SIMULATORS: Cause = cause(
    "iOS simulators",
    "Simulated devices and their data, where `xcrun simctl delete unavailable` removes those \
     Xcode can no longer run.",
);
const SIMULATOR_RUNTIMES: Cause = cause(
    "simulator runtimes",
    "Operating system images for the simulators, removed with `xcrun simctl runtime delete` or \
     in Xcode's settings.",
);
const HOMEBREW: Cause = cause(
    "Homebrew packages",
    "Software installed by Homebrew, where `brew cleanup` removes old versions and \
     `brew uninstall` removes a package.",
);
const HOMEBREW_CACHE: Cause =
    cause("Homebrew cache", "Downloads kept by Homebrew, cleared with `brew cleanup --prune=all`.");
const GIT_DATA: Cause = cause(
    "Git repository data",
    "The history and working data of a Git repository, which `git gc` compacts.",
);
const GIT_OBJECTS: Cause = cause(
    "Git objects",
    "Every version of every file in a Git repository, which `git gc` compacts.",
);
const GIT_LFS: Cause = cause(
    "Git LFS files",
    "Large files kept by Git LFS, where `git lfs prune` removes old ones that were already pushed.",
);

pub(super) const RULES: &[Rule] = &[
    folder("node_modules", NODE_MODULES, "/home/demo/app/node_modules"),
    folder("node_modules/.pnpm", PNPM_LINKS, "/home/demo/app/node_modules/.pnpm"),
    folder("appdata/local/npm-cache", NPM_CACHE, "C:/Users/demo/AppData/Local/npm-cache"),
    folder(".npm/_cacache", NPM_CACHE, "/home/demo/.npm/_cacache"),
    folder("pnpm/store", PNPM_STORE, "/home/demo/.local/share/pnpm/store"),
    folder(".pnpm-store", PNPM_STORE, "/home/demo/.pnpm-store"),
    folder("appdata/local/yarn/cache", YARN_CACHE, "C:/Users/demo/AppData/Local/Yarn/Cache"),
    folder("library/caches/yarn", YARN_CACHE, "/Users/demo/Library/Caches/Yarn"),
    folder(".cache/yarn", YARN_CACHE, "/home/demo/.cache/yarn"),
    folder(".yarn/cache", YARN_CACHE, "/home/demo/app/.yarn/cache"),
    folder(".yarn/berry/cache", YARN_CACHE, "/home/demo/.yarn/berry/cache"),
    folder(".cargo/registry", CARGO_REGISTRY, "/home/demo/.cargo/registry"),
    folder(".cargo/git", CARGO_GIT, "/home/demo/.cargo/git"),
    // `target` alone says nothing, so only the folders Cargo puts in it count.
    folder("target/debug", CARGO_TARGET, "/home/demo/app/target/debug"),
    folder("target/release", CARGO_TARGET, "/home/demo/app/target/release"),
    folder("target/*/debug", CARGO_TARGET, "/home/demo/app/target/wasm32-wasip1/debug"),
    folder("target/*/release", CARGO_TARGET, "/home/demo/app/target/wasm32-wasip1/release"),
    folder("appdata/local/pip/cache", PIP_CACHE, "C:/Users/demo/AppData/Local/pip/Cache"),
    folder("library/caches/pip", PIP_CACHE, "/Users/demo/Library/Caches/pip"),
    folder(".cache/pip", PIP_CACHE, "/home/demo/.cache/pip"),
    folder("appdata/local/uv/cache", UV_CACHE, "C:/Users/demo/AppData/Local/uv/cache"),
    folder(".cache/uv", UV_CACHE, "/home/demo/.cache/uv"),
    folder("anaconda3/pkgs", CONDA_PACKAGES, "C:/Users/demo/anaconda3/pkgs"),
    folder("miniconda3/pkgs", CONDA_PACKAGES, "/home/demo/miniconda3/pkgs"),
    folder("miniforge3/pkgs", CONDA_PACKAGES, "/home/demo/miniforge3/pkgs"),
    folder(".conda/pkgs", CONDA_PACKAGES, "/home/demo/.conda/pkgs"),
    folder("anaconda3/envs", CONDA_ENVS, "C:/Users/demo/anaconda3/envs"),
    folder("miniconda3/envs", CONDA_ENVS, "/home/demo/miniconda3/envs"),
    folder("miniforge3/envs", CONDA_ENVS, "/home/demo/miniforge3/envs"),
    folder(".conda/envs", CONDA_ENVS, "/home/demo/.conda/envs"),
    folder(".venv", PYTHON_ENV, "/home/demo/app/.venv"),
    folder("venv/lib/site-packages", PYTHON_ENV, "C:/dev/app/venv/Lib/site-packages"),
    folder("venv/lib/python*", PYTHON_ENV, "/home/demo/app/venv/lib/python3.13"),
    folder("lib/site-packages", SITE_PACKAGES, "C:/Python313/Lib/site-packages"),
    folder("lib/python*/site-packages", SITE_PACKAGES, "/usr/lib/python3.13/site-packages"),
    folder(".gradle/caches", GRADLE, "/home/demo/.gradle/caches"),
    folder(".gradle/wrapper", GRADLE, "/home/demo/.gradle/wrapper"),
    folder(".gradle/daemon", GRADLE, "/home/demo/.gradle/daemon"),
    folder(".m2/repository", MAVEN, "/home/demo/.m2/repository"),
    folder("go/pkg/mod", GO_MODULES, "/home/demo/go/pkg/mod"),
    folder("appdata/local/go-build", GO_BUILD, "C:/Users/demo/AppData/Local/go-build"),
    folder("library/caches/go-build", GO_BUILD, "/Users/demo/Library/Caches/go-build"),
    folder(".cache/go-build", GO_BUILD, "/home/demo/.cache/go-build"),
    folder(".nuget/packages", NUGET, "C:/Users/demo/.nuget/packages"),
    folder("appdata/local/nuget/v3-cache", NUGET, "C:/Users/demo/AppData/Local/NuGet/v3-cache"),
    folder(".local/share/nuget/v3-cache", NUGET, "/home/demo/.local/share/NuGet/v3-cache"),
    folder("appdata/local/android/sdk", ANDROID_SDK, "C:/Users/demo/AppData/Local/Android/Sdk"),
    folder("library/android/sdk", ANDROID_SDK, "/Users/demo/Library/Android/sdk"),
    folder("home/*/android/sdk", ANDROID_SDK, "/home/demo/Android/Sdk"),
    folder("android/sdk/system-images", ANDROID_IMAGES, "/home/demo/Android/Sdk/system-images"),
    folder(".android/avd", ANDROID_AVD, "C:/Users/demo/.android/avd"),
    folder(
        "developer/xcode/deriveddata",
        DERIVED_DATA,
        "/Users/demo/Library/Developer/Xcode/DerivedData",
    ),
    folder(
        "developer/xcode/archives",
        XCODE_ARCHIVES,
        "/Users/demo/Library/Developer/Xcode/Archives",
    ),
    folder(
        "developer/xcode/ios devicesupport",
        DEVICE_SUPPORT,
        "/Users/demo/Library/Developer/Xcode/iOS DeviceSupport",
    ),
    folder(
        "developer/coresimulator/devices",
        SIMULATORS,
        "/Users/demo/Library/Developer/CoreSimulator/Devices",
    ),
    folder(
        "library/developer/coresimulator/volumes",
        SIMULATOR_RUNTIMES,
        "/Library/Developer/CoreSimulator/Volumes",
    ),
    folder(
        "library/developer/coresimulator/images",
        SIMULATOR_RUNTIMES,
        "/Library/Developer/CoreSimulator/Images",
    ),
    folder("opt/homebrew", HOMEBREW, "/opt/homebrew"),
    folder("usr/local/cellar", HOMEBREW, "/usr/local/Cellar"),
    folder("home/linuxbrew/.linuxbrew", HOMEBREW, "/home/linuxbrew/.linuxbrew"),
    folder("library/caches/homebrew", HOMEBREW_CACHE, "/Users/demo/Library/Caches/Homebrew"),
    folder(".cache/homebrew", HOMEBREW_CACHE, "/home/demo/.cache/Homebrew"),
    folder(".git", GIT_DATA, "/home/demo/app/.git"),
    folder(".git/objects", GIT_OBJECTS, "/home/demo/app/.git/objects"),
    folder(".git/lfs", GIT_LFS, "/home/demo/app/.git/lfs"),
];

#[cfg(test)]
mod tests {
    use crate::cause::tests::check;

    #[test]
    fn developer_paths() {
        check(&[
            ("C:/Users/Demo/appdata/LOCAL/NPM-Cache/_cacache", Some("npm cache")),
            ("C:/Users/demo/.cargo/registry/src/x", Some("cargo registry")),
            ("C:/dev/app/target/x86_64-pc-windows-msvc/release/deps", Some("Rust build output")),
            ("/Users/demo/Library/pnpm/store/v10", Some("pnpm store")),
            ("/Users/demo/Library/Developer/Xcode/DerivedData/App-abc", Some("Xcode build data")),
            ("/home/demo/Android/Sdk/system-images/android-35", Some("Android system images")),
            // Near misses: generic names, and folders above a match.
            ("/home/demo/app/target", None),
            ("/home/demo/app/build", None),
            ("/home/demo/app/dist", None),
            ("/home/demo/.cache", None),
            ("/home/demo/.cargo", None),
            ("/home/demo/go", None),
            ("/home/demo/venv", None),
            ("C:/Users/demo/AppData/Local", None),
            ("/Users/demo/Library/Caches", None),
        ]);
    }
}
