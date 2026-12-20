# Build DarkFi with Community Radio

The Radio plugin is optional. It adds a player and station directory to the full DarkFi app. You can listen to an existing station without running a station yourself.

## Source integration requirements

Community Radio is an optional, compile-time plugin for the DarkFi alpha application. It requires a compatible, functional DarkFi source checkout.

Obtain DarkFi from the [official upstream repository](https://git.dark.fi/darkrenaissance/darkfi) and follow its build requirements.

The [Community Radio integration guide](https://github.com/hsmplrt314/community-radio/blob/main/docs/integrate.md) provides the validated source revisions and integration procedure.

Existing Android installations can acquire Radio by installing a compatible Radio-enabled DarkFi build. Android update compatibility depends on the application package identity and signing certificate.

## Build

Start with a compatible DarkFi source checkout containing the Community Radio integration. Use the validated source revision documented in the Community Radio distribution when reproducing a tested build.

Use a separate build checkout if you also develop the desktop application. The Android asset target switches the forest video in the application assets directory.

From the repository root, enter the app directory and check for the build image.

```sh
cd bin/app
podman image inspect apk --format '{{.Id}}'
```

If the image is missing, review the Dockerfile in this directory and build the image here with `podman build -t apk -f Dockerfile .`. For later builds use the same reviewed image or follow the Android setup instructions for the chosen revision.

## Enable Community Radio

From bin/app, build the standard DarkFi Android application with the optional Radio plugin enabled.

```sh
make android RADIO=1
```

The resulting application is darkfi-app.apk. It retains the standard Android release features, including the main application schema, file logging, DarkIRC and DRK.

### Standard build without Radio

If you want the standard DarkFi application without Community Radio, run the following command instead.

```sh
make android
```

Choose one build configuration. Both commands produce `darkfi-app.apk` and use the existing `darkfi.darkfi_app` package identity. Running another build replaces the previous APK.

The Radio-enabled build prepares temporary Android configuration, registers the playback service and includes the Radio activity bridge. The original Java sources and quad.toml remain unchanged.

The build helper removes its temporary packaging directory when it exits. Cargo compilation artifacts remain available for subsequent builds.

The following files implement Android integration. Paths are relative to `bin/app/`.

| File | Purpose |
| --- | --- |
| `src/plugin/radio/RadioService.java` | Foreground media playback, audio focus and notification controls |
| `src/plugin/radio/MainActivity.inc` | Activity bridge included during Radio-enabled builds |
| `src/plugin/radio/android.rs` | Native playback commands and metadata exchange |
| `radio-android.toml` | Additional Android service and permission declarations |
| `src/plugin/radio/build-android.sh` | Isolated Android packaging |

The Radio-enabled application declares foreground media playback and notification permissions. The playback service is private to the application.

## Verify the application

After a successful build, check the resulting file.

```sh
test -s darkfi-app.apk
sha256sum darkfi-app.apk
```

When Android SDK Build Tools are available, verify the APK signature.

```sh
apksigner verify --verbose --print-certs darkfi-app.apk
```

A successful build produces one DarkFi application containing the selected plugins. Community Radio requires no separate Android installation.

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

For a fresh installation or compatible update using the APK produced by the build, run

```sh
adb install -r darkfi-app.apk
```

If you created a personally signed copy using the optional signing procedure above, install that copy instead.

```sh
adb install -r darkfi-app-local.apk
```

Choose the command corresponding to your signing method. For subsequent updates, retain the signing identity used for the original installation.
For an update, keep the package ID and signing identity consistent and use a version code at least as high as the installed version. If Android reports INSTALL_FAILED_UPDATE_INCOMPATIBLE, check the signing certificates before doing anything else. See [Android update requirements](https://developer.android.com/google/play/app-updates).

Open Radio and follow the [listener guide](listener.md). After a compatible upgrade, verify that saved stations remain available and that playback starts successfully.

The Radio plugin runs inside DarkFi. A separate station process is required only when operating your own station.
