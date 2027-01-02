// The running app's version, mirrored from package.json /
// src-tauri/tauri.conf.json / src-tauri/Cargo.toml — the
// phase7 test asserts all four agree, because the updater
// compares manifest versions against this line (strict semver
// from 1.0.0).
export const APP_VERSION = '1.0.14';
