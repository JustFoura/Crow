plugins {
    id("com.android.application")
}

android {
    namespace = "dev.crow.browser"
    // GeckoView 160 ships against the Android 17 QPR2 (37.2) APIs.
    compileSdk = 37
    compileSdkMinor = 2

    defaultConfig {
        applicationId = "dev.crow.browser"
        minSdk = 26
        targetSdk = 36
        versionCode = 36
        versionName = "0.1.${versionCode}"
    }

    // GeckoView ships every architecture in its AAR; without a split the APK
    // carries four copies of the engine. Crow targets the arm64 devices in
    // the field, so the split keeps the download sane.
    splits {
        abi {
            isEnable = true
            reset()
            include("arm64-v8a")
            isUniversalApk = false
        }
    }

    testOptions { unitTests.isIncludeAndroidResources = true }

    signingConfigs {
        val keystorePath = System.getenv("CROW_KEYSTORE_FILE")
        if (!keystorePath.isNullOrBlank()) {
            create("release") {
                storeFile = file(keystorePath)
                storePassword = System.getenv("CROW_KEYSTORE_PASSWORD") ?: ""
                keyAlias = System.getenv("CROW_KEY_ALIAS") ?: ""
                keyPassword = System.getenv("CROW_KEY_PASSWORD") ?: ""
            }
        }
    }

    buildTypes {
        debug {
            // Dev builds install side by side with the release app.
            applicationIdSuffix = ".dev"
        }
        release {
            // Leave release APKs unsigned unless a release keystore is supplied via env vars.
            signingConfigs.findByName("release")?.let { signingConfig = it }
        }
    }
}

dependencies {
    implementation("androidx.activity:activity:1.13.0")
    implementation("androidx.core:core:1.17.0")
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("org.mozilla.geckoview:geckoview:160.0.20261104181552")
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.robolectric:robolectric:4.16.1")
}
