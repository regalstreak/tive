plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
    id("org.jetbrains.kotlin.plugin.serialization")
}

// From the Firebase console. Without it, the app builds and stays connected instead.
val firebase = System.getenv("TIVE_FIREBASE")?.let { groovy.json.JsonSlurper().parse(file(it)) as Map<*, *> }

fun firebase(vararg path: Any): String = path.fold(firebase as Any?) { at, step ->
    if (step is Int) (at as? List<*>)?.get(step) else (at as? Map<*, *>)?.get(step)
}?.toString().orEmpty()

android {
    namespace = "app.tive"
    compileSdk = 36

    defaultConfig {
        // The id and key of the first Tive app, so that this updates it.
        applicationId = "com.tivecode.app"
        minSdk = 28
        targetSdk = 36
        versionCode = 109
        versionName = "0.1.1"
        val client = arrayOf<Any>("client", 0)
        mapOf(
            "APP" to firebase(*client, "client_info", "mobilesdk_app_id"),
            "KEY" to firebase(*client, "api_key", 0, "current_key"),
            "PROJECT" to firebase("project_info", "project_id"),
            "SENDER" to firebase("project_info", "project_number"),
        ).forEach { (name, value) -> buildConfigField("String", "FIREBASE_$name", "\"$value\"") }
        ndk { abiFilters += "arm64-v8a" }
    }

    signingConfigs {
        create("release") {
            System.getenv("TIVE_KEYSTORE")?.let {
                storeFile = file(it)
                storePassword = System.getenv("TIVE_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("TIVE_KEY_ALIAS") ?: "tivecode"
                keyPassword = System.getenv("TIVE_KEYSTORE_PASSWORD")
            }
        }
    }

    buildTypes {
        debug { applicationIdSuffix = ".debug" }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            if (System.getenv("TIVE_KEYSTORE") != null) signingConfig = signingConfigs.getByName("release")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    buildFeatures {
        compose = true
        buildConfig = true
    }
    packaging { resources.excludes += "/META-INF/{AL2.0,LGPL2.1}" }
}

kotlin { compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) } }

dependencies {
    implementation(platform("androidx.compose:compose-bom:2025.10.00"))
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.activity:activity-compose:1.11.0")
    implementation("androidx.core:core-ktx:1.17.0")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.9.4")
    implementation("org.jetbrains.kotlinx:kotlinx-serialization-json:1.9.0")
    // Blurs what is beneath glass. This version is made for the Compose above.
    implementation("dev.chrisbanes.haze:haze:1.7.1")
    // Reading pairing codes, without Google's services.
    implementation("androidx.camera:camera-camera2:1.5.0")
    implementation("androidx.camera:camera-lifecycle:1.5.0")
    implementation("androidx.camera:camera-view:1.5.0")
    implementation("com.google.zxing:core:3.5.3")
    // Films and sounds.
    implementation("androidx.media3:media3-exoplayer:1.10.2")
    implementation("androidx.media3:media3-ui-compose:1.10.2")
    implementation("com.google.firebase:firebase-messaging:25.0.1")
    // Firebase brings one from before permissions were asked for as we do.
    constraints { implementation("androidx.fragment:fragment:1.8.9") }
    testImplementation("junit:junit:4.13.2")
}
