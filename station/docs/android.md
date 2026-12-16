# Build DarkFi with Community Radio

The Radio plugin is optional. It adds a player and station directory to the full DarkFi app. You can listen to an existing station without running a station yourself.

## Build

Start with the full DarkFi checkout at the revision listed for the source release. Use a separate build checkout if you also develop the desktop app. The Android asset target switches the forest video in the app assets directory.

Use the DarkFi build prerequisites for that revision, including the Rust toolchain, GNU Make, wget and Podman. The app Makefile expects a local container image named apk. It also builds zkas for the event-graph circuits and fetches missing fonts and video assets. Network access is needed for missing build inputs.

From the repository root, enter the app directory and check for the build image.

```sh
cd bin/app
podman image inspect apk --format '{{.Id}}'
```

If the image is missing, review the Dockerfile in this directory and build the image here with `podman build -t apk -f Dockerfile .`. For later builds use the same reviewed image or follow the Android setup instructions for the chosen revision.

Build from bin/app in a clean checkout. If an APK from a previous build exists, preserve it elsewhere first. The Makefile can ignore a failed final move, so verify that a new file was created.

```sh
(
    set -e
    test ! -e darkfi-app.apk
    make android RELEASE_FEATURES="--features=schema-app,enable-filelog,enable-plugin-darkirc,enable-plugin-drk,enable-plugin-radio"
    test -s darkfi-app.apk
    sha256sum darkfi-app.apk
)
```

The feature list retains the main schema, file logging, DarkIRC and DRK. The final feature enables Radio. For the ordinary Android build without Radio, use the Makefile defaults.

## Choose a signing identity before first install

Android requires signed APKs. Each builder controls their own signing identity. Community Radio provides no shared keystore or precompiled APK. A release-mode Rust build can still produce a debug-signed Android package. A new container may generate a different debug key.

For repeatable local updates, follow the [Android signing guide](https://developer.android.com/studio/publish/app-signing) to create or reuse a private key. Keep the keystore and a protected backup outside the repository. Do not put passwords on the command line. A new key cannot update an existing installation signed with an unrelated certificate.

If Android SDK Build Tools are available on your PATH, the following optional example signs a separate copy with an **existing** personal keystore and alias. Replace the sample values first. Run it only on the APK you built yourself, and keep the original. If using a container, expose only the required files to a trusted local environment.

```sh
(
    set -e
    test ! -e darkfi-app-local.apk
    zipalign -c 4 darkfi-app.apk
    apksigner sign --ks "$HOME/private/my-android-key.p12" --ks-key-alias my-key --out darkfi-app-local.apk darkfi-app.apk
    apksigner verify --verbose --print-certs darkfi-app-local.apk
    sha256sum darkfi-app-local.apk
)
```

Record the signer certificate SHA-256 fingerprint and compare it on subsequent builds. If alignment fails, resolve it before signing. See the [apksigner reference](https://developer.android.com/tools/apksigner).

## Install and update

The current package ID is `darkfi.darkfi_app`. Check for an existing installation before installing. On an authorized Android test device with USB debugging enabled, run

```sh
adb devices
adb shell pm path darkfi.darkfi_app
```

If an existing copy has a different signer, stop. Use a separate test device or the original signing identity. Avoid the Makefile's install-apk and apk targets for upgrades because the install recipe invokes uninstall. Uninstalling can erase app data, including saved stations.

For a fresh installation or a compatible update of the personally signed copy above, run

```sh
adb install -r darkfi-app-local.apk
```

For an update, keep the package ID and signing identity consistent and use a version code at least as high as the installed version. If Android reports INSTALL_FAILED_UPDATE_INCOMPATIBLE, check the signing certificates before doing anything else. See [Android update requirements](https://developer.android.com/google/play/app-updates).

Open Radio and follow the [listener guide](listener.md). After an upgrade, check that existing stations remain available and audio resumes.
