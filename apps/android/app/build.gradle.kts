import java.security.MessageDigest

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.compose.compiler)
}

val NDK_VERSION = "29.0.14206865"
val repoRoot = rootProject.projectDir.resolve("../..").canonicalFile
val coreOut = repoRoot.resolve("target/android-core")
val iconsOut = layout.buildDirectory.dir("generated/wavex-icons")
val skipCore = providers.gradleProperty("wavexSkipCore").isPresent

val workspaceVersion = Regex("(?m)^version = \"([^\"]+)\"")
    .find(repoRoot.resolve("Cargo.toml").readText())?.groupValues?.get(1) ?: "0.0.0"
val buildNumber = providers.gradleProperty("wavexVersionCode").orNull?.toInt() ?: 1

val releaseKeystore = System.getenv("WAVEX_ANDROID_KEYSTORE")?.takeIf { file(it).exists() }

val buildCore by tasks.registering(Exec::class) {
    description = "Builds crates/mobile for Android and generates Kotlin bindings."
    val ndk = System.getenv("ANDROID_NDK_HOME")
        ?: androidComponents.sdkComponents.sdkDirectory.get().dir("ndk/$NDK_VERSION").asFile.path
    val libs = coreOut.resolve("jniLibs")
    val skip = skipCore
    workingDir = repoRoot
    commandLine("bash", "scripts/android/build-core.sh", coreOut.path)
    environment("ANDROID_NDK_HOME", ndk)
    onlyIf { !skip || libs.walkTopDown().none { it.name == "libwavex_mobile.so" } }
}

val genIcons by tasks.registering(Exec::class) {
    description = "Rasterizes the shared transcript icons."
    val out = iconsOut.get().asFile
    inputs.dir(repoRoot.resolve("apps/ios/Wavex/Assets.xcassets"))
    inputs.dir(repoRoot.resolve("assets/icons"))
    inputs.dir(repoRoot.resolve("apps/android/icons"))
    inputs.file(repoRoot.resolve("scripts/android/svg2vd.py"))
    outputs.dir(out)
    commandLine("bash", repoRoot.resolve("scripts/android/gen-icons.sh").path, out.resolve("assets/icons").path, out.resolve("res").path)
}

android {
    namespace = "codes.wavex.android"
    compileSdk = 37
    ndkVersion = NDK_VERSION

    defaultConfig {
        applicationId = "codes.wavex.android"
        minSdk = 29
        targetSdk = 37
        versionCode = buildNumber
        versionName = workspaceVersion
        buildConfigField("String", "TEST_EDGE", "\"\"")
        buildConfigField("String", "TEST_WORKOS_CLIENT", "\"\"")
        ndk { abiFilters += (System.getenv("WAVEX_ANDROID_ABIS") ?: "arm64-v8a x86_64").split(" ").filter { it.isNotBlank() } }
    }

    signingConfigs {
        if (releaseKeystore != null) {
            create("wavex") {
                storeFile = file(releaseKeystore)
                storePassword = System.getenv("WAVEX_ANDROID_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("WAVEX_ANDROID_KEY_ALIAS")
                keyPassword = System.getenv("WAVEX_ANDROID_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        debug {
            val edge = providers.gradleProperty("wavexTestEdge").orNull
            val client = providers.gradleProperty("wavexTestWorkosClient").orNull
            if (edge != null || client != null) {
                // Only canonical DNS origins and public WorkOS IDs may enter generated Java.
                val testEdgePattern = Regex("""https://(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z]{2,63}""")
                val testClientPattern = Regex("""client_[0-7][0-9A-HJKMNP-TV-Z]{25}""")
                if (edge != null && edge.length <= 261 && testEdgePattern.matches(edge) &&
                    edge != "https://edge.wavex.codes" && edge != "https://admin.wavex.codes" &&
                    edge != "https://wavex.codes" &&
                    client != null && testClientPattern.matches(client) &&
                    client != "client_01M98DYBTJS1G1N5WB38JH09V7") {
                    // A new pair must never inherit credentials, pending state, or core data.
                    val digest = MessageDigest.getInstance("SHA-256").digest("$edge\n$client".toByteArray())
                        .joinToString("") { "%02x".format(it) }
                    applicationIdSuffix = ".test$digest"
                    buildConfigField("String", "TEST_EDGE", "\"$edge\"")
                    buildConfigField("String", "TEST_WORKOS_CLIENT", "\"$client\"")
                } else {
                    // Gradle configures debug even for release tasks. Fail only a debug build.
                    applicationIdSuffix = ".invalid"
                    project.tasks.matching { it.name == "preDebugBuild" }.configureEach {
                        doFirst {
                            throw GradleException("Supply both a separate HTTPS test origin and its public WorkOS test client ID.")
                        }
                    }
                }
            }
        }
        release {
            isMinifyEnabled = false
            signingConfig = signingConfigs.findByName("wavex") ?: signingConfigs.getByName("debug")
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

    sourceSets["main"].apply {
        kotlin.directories.add(coreOut.resolve("kotlin").path)
        jniLibs.directories.add(coreOut.resolve("jniLibs").path)
        assets.directories.add(repoRoot.resolve("apps/ios/Wavex/Fonts").path)
        assets.directories.add(iconsOut.get().asFile.resolve("assets").path)
        res.directories.add(iconsOut.get().asFile.resolve("res").path)
    }

    packaging {
        jniLibs { useLegacyPackaging = true }
        dex { useLegacyPackaging = true }
    }
}

tasks.named("preBuild") { dependsOn(buildCore, genIcons) }

dependencies {
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.core.splashscreen)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.lifecycle.viewmodel.compose)
    implementation(libs.androidx.lifecycle.process)
    implementation(libs.androidx.navigation.compose)
    implementation(libs.androidx.browser)
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.ui.graphics)
    implementation(libs.compose.ui.tooling.preview)
    implementation(libs.compose.foundation)
    implementation(libs.compose.material3)
    implementation(libs.kotlinx.coroutines.android)
    implementation("${libs.jna.get()}@aar")
    implementation(libs.webrtc)
    debugImplementation(libs.compose.ui.tooling)
    testImplementation(libs.junit)
}

kotlin {
    compilerOptions {
        optIn.addAll(
            "androidx.compose.material3.ExperimentalMaterial3Api",
            "androidx.compose.material3.ExperimentalMaterial3ExpressiveApi",
        )
    }
}
