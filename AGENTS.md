# Teams Linux development

- Build the desktop application in Rust with Iced and wgpu.
- Exercise changes with `--demo`, synthetic fixtures, and local servers. Use
  sample data in screenshots and issue reports. Keep work-account data,
  credentials, and raw captures out of commits and logs.
- Keep protocol identifiers separate from translated text. Use the catalog in
  `locales/` for interface strings.
- Record the checks you ran in the pull request. For a visual change include a
  reproducible demo command, and for a parser change exercise representative
  input and failure paths.
- **At the end of every user-facing feature or fix, build and reinstall the local
  Flatpak so the user can test immediately:** run `scripts/install-flatpak.sh`.
  - **Never** package a host-compiled `target/release/teams-linux-rs` binary into
    the Flatpak on newer distros (e.g. Fedora with glibc 2.43+/OpenSSL 4
    `libssl.so.4`), because `org.gnome.Platform//50` ships glibc 2.42 and
    `libssl.so.3` and the app will fail to launch.
  - `scripts/install-flatpak.sh` compiles inside `org.gnome.Sdk//50` (using
    `target/flatpak/`), runs `scripts/build-flatpak.sh` (which enforces an `ldd`
    ABI check against `org.gnome.Platform//50`), reinstalls `--user`, and
    verifies `/app/bin/teams-linux-rs` inside the installed Flatpak sandbox.
