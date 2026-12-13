plugins {
    id("com.android.application") version "9.3.1"
}

android {
    namespace = "dev.rehearse.helper"
    compileSdk = 36
    defaultConfig {
        applicationId = "dev.rehearse.helper"
        minSdk = 26
        targetSdk = 36
        versionCode = 1
        versionName = "1"
    }
    buildTypes {
        // Signed with the build machine's debug key, so Android installs it; it holds no secret.
        getByName("release") { signingConfig = signingConfigs.getByName("debug") }
    }
}
