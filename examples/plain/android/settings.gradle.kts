// An Android app in plain Java, with nothing of Rehearse inside: driven from
// outside through UIAutomator (`driver: outside`).
pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}
plugins {
    id("com.android.application") version "9.3.1" apply false
}
dependencyResolutionManagement {
    repositories {
        google()
        mavenCentral()
    }
}
rootProject.name = "plain"
include(":app")
