plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

val goClient = rootDir.resolve("../../client/android/app/src/main")

android {
    namespace = "io.usbridge.client"
    compileSdk = 36

    defaultConfig {
        applicationId = "io.usbridge.client"
        minSdk = 26
        targetSdk = 36
        // The numbering of the released app (major 7 digits, minor 5, patch),
        // above every 3.x and below the final 4.0.0.
        versionCode = 39_900_001
        versionName = "4.0.0-alpha.1"
    }

    // ORG_GRADLE_PROJECT_idSuffix=.test installs beside the released app.
    buildTypes {
        debug { applicationIdSuffix = providers.gradleProperty("idSuffix").orNull }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
    }
}

// What the C code of the Go client calls, until both move here.
val bridges = layout.buildDirectory.dir("generated/bridges")
val copyBridges = tasks.register<Sync>("copyBridges") {
    from(goClient.resolve("java")) {
        listOf("VulkanOverlayBridge", "VideoSurfaceBridge", "PhaseBridge", "HapticBridge").forEach { include("**/$it.kt") }
    }
    into(bridges)
}
android.sourceSets["main"].java.srcDir(bridges.get().asFile)

val looks = layout.buildDirectory.dir("generated/looks")
val copyLooks = tasks.register<Sync>("copyLooks") {
    from(goClient.resolve("res")) { include("mipmap*/**", "values*/**") }
    into(looks)
}
android.sourceSets["main"].res.srcDir(looks.get().asFile)
tasks.named("preBuild") { dependsOn(copyBridges, copyLooks) }

dependencies {
    // For the themes in the shared resources.
    implementation("androidx.appcompat:appcompat:1.6.1")
    // Reads QR codes from the camera.
    implementation("com.journeyapps:zxing-android-embedded:4.3.0")
}
