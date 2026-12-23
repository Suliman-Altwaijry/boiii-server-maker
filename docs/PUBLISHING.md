# Publishing to GitHub

## Source repository

1. Create an empty GitHub repository with your chosen name. Leave GitHub's initial README, license, and `.gitignore` options unchecked.
2. From this project's root, initialize Git and inspect the files before committing:

   ```powershell
   git init -b main
   git add .
   git status --short
   git diff --cached --stat
   ```

   Include `.cargo`, `.github`, `crates`, `docs`, `installer`, `xtask`, both Cargo files, and root documentation/configuration files. Keep `target`, `dist`, local runtime data, and credentials out of the commit. `.gitignore` applies to Git; it does not filter files dragged into GitHub's browser uploader.

3. Commit and push using the repository URL GitHub provides:

   ```powershell
   git commit -m "Initial public release"
   git remote add origin https://github.com/YOUR-USERNAME/YOUR-REPOSITORY.git
   git push -u origin main
   ```

4. Confirm the Windows CI workflow passes. Suggested repository description: **Windows desktop app for setting up and managing BOIII Zombies dedicated servers, built with Rust.** Suggested topics: `rust`, `windows`, `boiii`, `black-ops-3`, `zombies`, `dedicated-server`.
5. Under **Settings > General > Social preview**, upload `assets/branding/social-preview.png` (1280 x 640) so links to the repository show the banner.

## Release assets

1. Give the release its number, for example `cargo xtask version 0.52.0`. That changes `Cargo.toml`, `Cargo.lock` and the README, and turns "Unreleased" in `CHANGELOG.md` into the number. `cargo xtask notes` shows what the release will say. Then run `cargo test --workspace --locked` and `cargo xtask package` on Windows, and commit.
2. Smoke-test the generated installer and installed application. Record which in-game checks were actually performed; see [testing notes](TESTING.md).
3. Push a tag with the same version:

   ```powershell
   git tag v0.52.0
   git push origin v0.52.0
   ```

   The **Release draft** workflow tests and builds everything again and prepares a draft release with the installer, the portable zip, their SHA-256 checksums, and the changes from `CHANGELOG.md`. It stops if the tag and `Cargo.toml` disagree, if the changelog has nothing about this version, or if a package in the programs has a known security hole (`cargo xtask audit`).
4. Open the draft on GitHub, read it through, add known limitations, and press **Publish release**.

Once the release is public, the app tells everybody with an older version about it, within a day. It asks for the newest release of the `repository` in `Cargo.toml`: change that line if the project moves. Drafts and pre-releases are not announced.

To publish by hand instead, create the release yourself and attach the files from `dist` rather than committing them.

`LICENSES.txt`, which is packed with the programs, is written at every build from the packages in `Cargo.lock`. Verify the origin and redistribution terms of other bundled assets, including the community lobby script, before public distribution. Do not include game files or downloaded BOIII client binaries.
