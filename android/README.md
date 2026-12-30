# The Android app

The build needs JDK 21 at `JAVA_HOME` and the Android SDK at
`ANDROID_HOME`, with the `platforms;android-37.1` and
`build-tools;37.0.0` packages.  From this directory:

```
./gradlew check          # every gate: ktfmt, lint, the tests, and coverage
./gradlew ktfmtFormat    # format the Kotlin and the Gradle scripts
./gradlew assembleDebug  # app/build/outputs/apk/debug/app-debug.apk
```

The tests run on the JVM under Robolectric, with no emulator.  The
palette test reads `../server/src/web/static/transom.css`, so the app's
colors in `theme/Palette.kt` change in the same commit as the
stylesheet's.

## Testing against a real server

The tests that talk to a server run a real transom and a real
`test-issuer`, with no fakes of the API.  The `buildServer` task builds
both with cargo, and `test-redis` with them, into `../target/debug/`,
before the tests run, so the build also needs the Rust toolchain that
`../rust-toolchain.toml` names, through rustup.  It reruns cargo only
when a file under `../server/`, `../test-issuer/`, `../test-redis/`, or
the workspace's `Cargo.toml`, `Cargo.lock`, or `rust-toolchain.toml`
changes.  Cargo runs as many jobs as the machine
has cores unless `CARGO_BUILD_JOBS` says fewer:

```
CARGO_BUILD_JOBS=4 ./gradlew check
```

The tests get a Redis as the server's own tests do: the `test-redis`
binary, which `buildServer` builds too, starts one in Docker for the
test JVM and removes it when the JVM exits, unless
`TRANSOM_TEST_REDIS_URL` names a Redis to use instead.  Each test's
server keeps its keys under a prefix of its own, so tests never see each
other's keys.

A test gets its server from the `TestServer` rule in
`app/src/test/kotlin/sh/transom/testserver/`, which says how to use
it.

## The end-to-end test

`end-to-end.sh` signs in on an emulator through the Custom Tab,
answers a question from its notification, and asks one from the app,
whose answer comes as a notification, against a transom and a
`test-issuer` it starts on this machine.  It gets its Redis as the
tests do, and needs a running emulator with Chrome, such as Android 37
with Google's APIs, and that emulator's serial, so it never runs on a
phone that is also connected:

```
ANDROID_SERIAL=emulator-5554 ./end-to-end.sh
```

It uninstalls the app from the emulator first, so the test starts at
the sign-in screen.

## Building with FCM

The server wakes the app through Firebase Cloud Messaging when the
build has the Firebase project's four values, the outputs of
`../gateway/firebase.tf`, as Gradle properties.  Put them in
`~/.gradle/gradle.properties`, or pass each with `-P`:

```
transom.firebase.projectId=…
transom.firebase.applicationId=…
transom.firebase.apiKey=…
transom.firebase.senderId=…
```

The app starts Firebase from them itself, so the build needs no
`google-services.json`.  Settings then offers Google Play services
delivery beside the direct connection to the server.  A build without
all four, or a phone without Google Play services, offers only the
direct connection.
CI reads them from the repository's variables
`TRANSOM_FIREBASE_PROJECT_ID`, `TRANSOM_FIREBASE_APPLICATION_ID`,
`TRANSOM_FIREBASE_API_KEY`, and `TRANSOM_FIREBASE_SENDER_ID`.

## Releases

transom releases everything it ships together: the server's image, the
gateway's image, this app, and the desktop app, under one tag.  A push
to `main` that changes any of them, and passes every check, this app's
end-to-end test among them, publishes one GitHub release.  A push that
changes none of them, such as one to the plans, publishes none.  The
release's tag is the run's UTC time and short commit, such as
`20261105123000-826660a`, which the images carry too.  It holds
`transom-<tag>.apk`, the desktop app's `.deb`, and `SHA256SUMS`, and its
notes name the commit it was built from.

The app's release job builds `assembleRelease` from a fresh checkout,
with no Gradle cache.  Its version name is the tag, and its version code
is the tag's time in whole minutes since the Unix epoch, so each
release's code is higher than the one before.  It passes both as Gradle
properties:

```
-Ptransom.versionName=20261105123000-826660a -Ptransom.versionCode=29372428
```

A build without them is version 1, named `dev`.

The APK is signed with APK signature schemes v2 and v3.  The release key
is a PKCS12 keystore with the key alias `transom`, kept in the GitHub
environment `release`, which only `main` may deploy to.  The job decodes
the keystore into the runner's temporary directory for the build and
deletes it afterwards.  Gradle signs the release build when
`TRANSOM_RELEASE_KEYSTORE_FILE` names the keystore and
`TRANSOM_RELEASE_KEYSTORE_PASSWORD` holds the password of both the store
and the key.  Without them, the release APK is unsigned.  Before
publishing, the job reads the signing certificate out of the APK with
`apksigner` and fails if it is not the release certificate, whose
SHA-256 fingerprint is:

```
43:9B:0D:00:20:3D:3C:E2:04:F3:A0:11:D0:52:52:9A:F0:ED:B2:7E:6B:5A:38:F4:8A:2C:50:4F:50:41:DB:37
```

### Verifying an APK

Download the APK and `SHA256SUMS` from the release, then check three
things:

```
gh attestation verify transom-<tag>.apk --repo chrisguidry/transom
sha256sum --check SHA256SUMS
apksigner verify --print-certs transom-<tag>.apk
```

The attestation shows that this repository's Android workflow built the
APK, and from which commit.  The checksum shows that the file is the one
the release published.  `apksigner`, from the Android SDK's build tools,
prints the signing certificate's SHA-256 digest, which must be the
fingerprint above, in lower case and without its colons.

### Installing with Obtainium

In [Obtainium](https://github.com/ImranR98/Obtainium), add an app with
the source URL `https://github.com/chrisguidry/transom`.  Obtainium
offers the newest release's APK and installs each later release as an
update.  Verify the first APK as above before installing it.  After
that, Android refuses an update signed with any other key.

## Changing a dependency

Gradle checks every dependency against the SHA-256 checksums in
`gradle/verification-metadata.xml`, and Dependabot does not update that
file.  After a version changes in `gradle/libs.versions.toml`, by hand or
in a Dependabot pull request, delete the file, so the old version's
checksums go with it, and write it again with every task that resolves
dependencies.  Write it from an empty Gradle home: with a warm cache,
Gradle skips some of the files that a fresh CI runner downloads, and CI
then fails on them.

```
rm gradle/verification-metadata.xml
GRADLE_USER_HOME=$(mktemp -d) ./gradlew --no-daemon \
  --write-verification-metadata sha256 --no-configuration-cache \
  check assembleDebug assembleDebugAndroidTest assembleRelease ktfmtFormat help
```

Then read the diff: each new checksum should belong to the version that
changed.

On a Dependabot pull request, the Dependabot verification metadata
workflow writes the file on GitHub's runner from main's Gradle cache,
keeping the existing entries rather than starting empty, and commits it
to the pull request's branch as the chrisguidry-dependabot GitHub App. It
runs after each push to the branch by Dependabot or by the repository's
owner, so a rebase from the pull request's page also writes the file.

Robolectric runs offline, from the framework jar that
`robolectric-android-all` names in the catalog.  When Robolectric
changes, that version changes with it: it is the one Robolectric's
`DefaultSdkProvider` lists for SDK 37.
