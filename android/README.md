# Crow Android

Status: **Experimental**.

This directory holds the experimental Android browser targeting Android 8.0, API 26, and newer using GeckoView 160.

## Build

Requires Java and the Android SDK configured for Gradle.

```sh
./gradlew :app:assembleDebug
```

The debug APK is written to `app/build/outputs/apk/debug/app-arm64-v8a-debug.apk`.

## Test

```sh
./gradlew :app:testDebugUnitTest
```

See the root [README.md](../README.md) for feature status, built-in protections, storage caveats, and deferred desktop features.
