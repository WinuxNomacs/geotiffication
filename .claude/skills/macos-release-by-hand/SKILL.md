---
name: macos-release-by-hand
description: Use when the files of a release for macOS have to be made on a Mac instead of by the release workflow, because GitHub's Macs are not available or the macOS job cannot sign. Covers leaving macOS out of the workflow, a build that names no user folder, signing and notarizing with the Developer ID of the Mac's keychain, and adding the disk image to the draft.
---

# The files for macOS, made on a Mac

The release workflow makes them by default. This is the fallback, which the user chose on 2026-12-18. It gives the disk image only: the
package for Python on macOS has to come from the workflow, since PyPI takes only packages with its proof of origin, so that release has
none for macOS. The disk image has no proof of origin from GitHub either; Apple's notarization vouches for it instead.

Ask the user before each step that publishes or changes the repository's settings: setting the variable, pushing the tag, uploading.

## Once on the Mac

The user does these, since they hold the passwords:

- The certificate "Developer ID Application" of their Apple Developer account is in the login keychain (Xcode > Settings > Accounts, or
  developer.apple.com). `security find-identity -v -p codesigning` names it.
- `xcrun notarytool store-credentials geotiffy-notary` keeps what the notary service needs in the keychain, under the profile name
  `geotiffy-notary`. It asks for the Apple ID, the team and an app-specific password.

## Steps

1. Before the tag is pushed, set the repository variable `RELEASE_WITHOUT_MACOS` to `true` (`gh variable set RELEASE_WITHOUT_MACOS --body true`),
   so that the workflow makes the draft without the files for macOS. Delete it afterwards (`gh variable delete RELEASE_WITHOUT_MACOS`).
   If the workflow already ran and only its macOS job failed, start it again in this way instead.
2. Build the tagged commit in a worktree of its own, with the folders of the user mapped away and the build outside the home folder.
   GDAL keeps the folder of its build in the program, and `cargo xtask package` refuses a program that names a user folder:

   ```bash
   git worktree add /private/tmp/geotiffy-release "v$VERSION"
   cd /private/tmp/geotiffy-release
   export RUSTFLAGS="--remap-path-prefix=$HOME=~" CFLAGS="-ffile-prefix-map=$HOME=~" CXXFLAGS="-ffile-prefix-map=$HOME=~"
   export CARGO_TARGET_DIR=/private/tmp/geotiffy-release-build
   cargo xtask fetch
   cargo build --release --locked
   cargo nextest run --release --locked --workspace
   GEOTIFFY_SIGN_IDENTITY="Developer ID Application: <name> (<team>)" GEOTIFFY_NOTARY_PROFILE=geotiffy-notary \
     cargo xtask package --program "$CARGO_TARGET_DIR/release/geotiffy"
   ```

   The package step signs, notarizes (minutes) and staples. It stops with Apple's answer when the image is not accepted.
3. Check the image as the workflow does: mount it read-only, `spctl --assess --type execute --verbose` on the application, `xcrun stapler
   validate` on the image, and `installer/try-program.sh` on `Geotiffy.app/Contents/MacOS/geotiffy`.
4. Add it to the draft, and its line to the checksums:

   ```bash
   gh release upload "v$VERSION" "dist/geotiffy-$VERSION-macos-arm64.dmg"
   gh release download "v$VERSION" --pattern SHA256SUMS --dir /private/tmp/geotiffy-sums
   (cd dist && shasum -a 256 "geotiffy-$VERSION-macos-arm64.dmg") >> /private/tmp/geotiffy-sums/SHA256SUMS
   gh release upload "v$VERSION" /private/tmp/geotiffy-sums/SHA256SUMS --clobber
   ```

5. Remove the worktree and the build (`git worktree remove /private/tmp/geotiffy-release`, then the build folder), and the variable.
