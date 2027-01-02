<img src="assets/sozle.svg" width="72" alt="">

# sözle

Speak instead of typing, in any app. *sözle* is Turkmen for "speak"; its ö is the face in the logo.

Hold the shortcut (F9; Option+Space on a Mac), speak, let go: the text is typed where your cursor is. Or tap the shortcut
to start and tap again to stop. Esc cancels. Everything is recognized on your own device by
[TinyASR](https://github.com/dkaraush/tinyasr), in 70+ languages. The internet is used only to download the languages you
choose, and by the computer app to ask GitHub once a day for a new version, which Settings can turn off.

- The words appear beside your cursor while you speak (on computers).
- History with search, and the last recordings, so a dictation can be written again if something went wrong.
- Your own words and names, and corrections for what is always heard wrongly.
- No clipboard tricks on Windows and macOS: the text is typed. If it cannot be typed, it is copied and you are told.
- In English, Russian and Turkmen, like your system or as you choose.
- Nothing runs while you do not speak: no processor use, a few MB of memory.
- A command line for scripts and AI agents: `sozle help`.

## Systems

| | |
|---|---|
| Windows 10+ | `sozle-setup.exe` installs it for you alone, without an administrator (`sozle-setup-arm64.exe` for ARM). Or take `sozle.exe`, the whole program, and run it from anywhere. Both update themselves when you press Update. Windows may warn that it does not know the program, which is not signed: More info, Run anyway |
| macOS 11+ | unpack `sozle-macos.zip` and open it. The first time macOS blocks it: System Settings, Privacy & Security, Open Anyway. Then allow the microphone and Accessibility (for typing) |
| Linux | `.deb` for Debian 12+ and Ubuntu 20.04+, `.rpm` for Fedora and openSUSE, `.pkg.tar.zst` for Arch; anywhere else unpack the `.tar.gz` and run `./install-linux.sh`. X11: everything works. Wayland gives shortcuts only to the desktop itself: in its keyboard settings, add one that runs `sozle toggle`; for typing install `wtype`, or paste the copied text. On GNOME the tray icon needs the AppIndicator extension |
| Android 10+ | one APK: `arm64-v8a` for nearly all phones, `armeabi-v7a` for old 32-bit ones, `x86_64` for emulators |

On the phone there are three ways to dictate: a **bubble** above your normal keyboard in every app (tap it and speak, or
hold it while you speak, drag it to either side, or onto the moon to snooze it for 10 minutes; shaking
the phone brings it back), a **voice keyboard**, and the **app itself**.

## How it is built

| Folder | |
|---|---|
| `core/` | everything without a system: languages and downloads, recognition, words, settings, history. Used by every app |
| `desktop/` | the desktop app. `main.rs` decides, each other file does one thing; what differs between systems is only in `src/os/` |
| `android/` | the phone app in Kotlin; `engine/` is its thin bridge to `core` |
| `package/` | what the finished downloads need |
| `vendor/tinyasr` | TinyASR, commit `caecfc07` (the version on crates.io is too old for the current models) |

Desktop: `cargo build --release -p sozle` (Linux needs `libasound2-dev`; a Mac runs `package/macos.sh`; `package/windows.sh` makes the setup file with NSIS).

Android: `rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android`, then in `android/` with
`JAVA_HOME` set to Android Studio's `jbr` folder: `./gradlew assembleRelease`.

Tests: `cargo test --release`. Those in `core/src/engine.rs` need the languages en, ru and tk unpacked in `models/`
(copy them from the `models` folder of an installed sözle).

`.github/workflows/build.yml` builds all desktop versions on GitHub.

Your texts, settings and languages are in `%LOCALAPPDATA%\sozle`, `~/Library/Application Support/sozle` or
`~/.local/share/sozle`; `SOZLE_DIR` chooses another folder.

sözle is under the [MIT licence](license). Parts by others keep their own: TinyASR and its models Apache-2.0, Silero VAD
MIT; see `notice.md`. Test clips: FLEURS (CC BY 4.0), Common
Voice (CC0).
