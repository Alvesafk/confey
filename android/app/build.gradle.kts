plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

val repoRoot = rootProject.projectDir.parentFile
val rustJniLibs = layout.buildDirectory.dir("rustJniLibs")
val generatedBindings = layout.buildDirectory.dir("generated/uniffi")
val rustAbis = mapOf(
    "arm64-v8a" to "aarch64-linux-android",
    "armeabi-v7a" to "armv7-linux-androideabi",
    "x86_64" to "x86_64-linux-android",
)

android {
    namespace = "app.confey"
    compileSdk {
        version = release(37) { minorApiLevel = 1 }
    }
    ndkVersion = "28.2.13676358"

    defaultConfig {
        applicationId = "app.confey"
        minSdk = 26
        targetSdk = 36
        versionCode = 4
        versionName = "1.3.0"
        ndk { abiFilters += rustAbis.keys }
    }

    signingConfigs {
        System.getenv("CONFEY_KEYSTORE")?.let { keystore ->
            create("release") {
                storeFile = file(keystore)
                storePassword = System.getenv("CONFEY_KEYSTORE_PASSWORD")
                keyAlias = "confey"
                keyPassword = System.getenv("CONFEY_KEYSTORE_PASSWORD")
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            signingConfig = signingConfigs.findByName("release")
        }
    }

    buildFeatures {
        compose = true
    }

    // The host window embeds the same font files, so they live with the other brand assets.
    sourceSets["main"].assets.directories.add(repoRoot.resolve("assets/brand/fonts").path)
    sourceSets["main"].jniLibs.directories.add(rustJniLibs.get().asFile.path)
    sourceSets["main"].kotlin.directories.add(generatedBindings.get().asFile.path)
}

val buildRust = tasks.register<Exec>("buildRust") {
    group = "rust"
    description = "Builds confey-ffi for every Android ABI."
    workingDir = repoRoot
    val abiArgs = rustAbis.keys.flatMap { listOf("-t", it) }
    commandLine(
        listOf("cargo", "ndk") + abiArgs +
            listOf("-o", rustJniLibs.get().asFile.path, "build", "-p", "confey-ffi", "--release"),
    )
}

val generateBindings = tasks.register<Exec>("generateBindings") {
    group = "rust"
    description = "Generates the Kotlin bindings from the compiled library."
    dependsOn(buildRust)
    workingDir = repoRoot
    val library = repoRoot.resolve("target/aarch64-linux-android/release/libconfey_ffi.so")
    commandLine(
        "cargo", "run", "-q", "-p", "confey-ffi", "--bin", "uniffi-bindgen", "--",
        "generate", "--library", library.path, "--language", "kotlin",
        "--no-format", "--out-dir", generatedBindings.get().asFile.path,
    )
}

tasks.configureEach {
    if (name.startsWith("merge") && name.endsWith("JniLibFolders")) dependsOn(buildRust)
    if (name.startsWith("compile") && name.contains("Kotlin")) dependsOn(generateBindings)
}

dependencies {
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.foundation)
    implementation(libs.compose.material3)
    implementation(libs.activity.compose)
    implementation(libs.lifecycle.viewmodel.compose)
    implementation(libs.camera.camera2)
    implementation(libs.camera.lifecycle)
    implementation(libs.camera.view)
    implementation(libs.mlkit.barcode)
    implementation("${libs.jna.get()}@aar")

    testImplementation(libs.junit)
    testImplementation(libs.kotlin.test.junit)
}
