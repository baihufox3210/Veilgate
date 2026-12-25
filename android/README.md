# Veilgate for Android

The dashboard as an app, for Android 8 and later. The app shows the pages of
your own server, so it is up to date whenever the server is.

## Build

You need JDK 17 and the Android SDK (platform 35, build tools 35.0.0).

```sh
./gradlew assembleRelease -PveilgateServer=https://veilgate.example.com
```

`veilgateServer` is the address the app starts with. Without it, the app asks on
the first start. Hold the app's icon and choose **Change server** to move to
another one.

A release needs a key of your own. Put its details in `signing.properties` here,
or anywhere else with `-PveilgateSigning=/path/to/signing.properties`:

```properties
storeFile=/path/to/veilgate.p12
storePassword=…
keyAlias=veilgate
keyPassword=…
```

Keep the key: Android only installs an update that is signed with the same one.

## Install

```sh
adb install -r app/build/outputs/apk/release/app-release.apk
```

## Single sign-on

Providers such as Google refuse to run inside an app, so the app opens the
phone's browser. The server answers with a code that works once, for two minutes,
and only together with a secret that never leaves the app. This needs a server
that has `/v1/veilgate/auth/oidc/app`.
