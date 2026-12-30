pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
        // Mozilla's repository hosts GeckoView releases, pinned per build.
        maven("https://maven.mozilla.org/maven2")
    }
}

rootProject.name = "CrowBrowserAndroid"
include(":app")
