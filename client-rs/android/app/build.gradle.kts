plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

// Like 4.0.3129-alpha, from scripts/version.sh. On Windows build.sh has to say
// it: the bash that is found from here is the one of WSL.
val version = providers.environmentVariable("USBRIDGE_APP_VERSION")
    .orElse(providers.exec { commandLine("bash", rootDir.resolve("../../scripts/version.sh").path) }.standardOutput.asText).get().trim()

val goClient = rootDir.resolve("../../client/android/app/src/main")

android {
    namespace = "io.usbridge.client"
    compileSdk = 36

    defaultConfig {
        applicationId = "io.usbridge.client"
        minSdk = 26
        targetSdk = 36
        // The numbering of the released app: 40003129 for 4.0.3129.
        versionCode = version.substringBefore('-').split('.').map(String::toInt).let { (major, minor, patch) -> major * 10_000_000 + minor * 100_000 + patch }
        versionName = version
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

// What the C code of the Go client calls, and its service for signing in, until
// they move here.
val bridges = layout.buildDirectory.dir("generated/bridges")
val copyBridges = tasks.register<Sync>("copyBridges") {
    from(goClient.resolve("java")) {
        listOf("VulkanOverlayBridge", "VideoSurfaceBridge", "PhaseBridge", "HapticBridge", "SignInKeepAliveService").forEach { include("**/$it.kt") }
    }
    into(bridges)
}
android.sourceSets["main"].java.srcDir(bridges.get().asFile)

val looks = layout.buildDirectory.dir("generated/looks")
val copyLooks = tasks.register<Sync>("copyLooks") {
    from(goClient.resolve("res")) { include("values*/**") }
    into(looks)
}
android.sourceSets["main"].res.srcDir(looks.get().asFile)
tasks.named("preBuild") { dependsOn(copyBridges, copyLooks) }

dependencies {
    // For the themes in the shared resources.
    implementation("androidx.appcompat:appcompat:1.6.1")
    // Shows a page to sign in over the app.
    implementation("androidx.browser:browser:1.8.0")
    // Reads QR codes from the camera.
    implementation("com.journeyapps:zxing-android-embedded:4.3.0")
}
