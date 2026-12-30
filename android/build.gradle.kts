buildscript {
    dependencies {
        // GeckoView 160 is compiled with Kotlin 2.4, whose metadata AGP 9's
        // default KGP (2.2) cannot read; the documented classpath override
        // points the built-in Kotlin support at a newer compiler.
        classpath("org.jetbrains.kotlin:kotlin-gradle-plugin:2.4.21")
    }
}

plugins {
    id("com.android.application") version "9.4.0" apply false
}
