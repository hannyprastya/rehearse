// Rehearse's helper on an Android device, built into helper.apk, which the
// rehearse binary carries: `cargo xtask helper` builds it again.
pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}
dependencyResolutionManagement {
    repositories {
        google()
        mavenCentral()
    }
}
rootProject.name = "helper"
