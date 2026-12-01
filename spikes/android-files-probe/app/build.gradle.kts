plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    compileSdk = 36
    namespace = "dev.webwrap.probe"
    defaultConfig {
        applicationId = "dev.webwrap.probe"
        minSdk = 24
        targetSdk = 36
        versionCode = 1
        versionName = "1"
    }
    kotlinOptions {
        jvmTarget = "1.8"
    }
}

dependencies {
    implementation("androidx.webkit:webkit:1.14.0")
}
