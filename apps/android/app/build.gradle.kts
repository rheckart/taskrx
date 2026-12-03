import java.util.Properties

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.kotlin.serialization)
    alias(libs.plugins.ksp)
}

// CONVEX_URL and CLERK_PUBLISHABLE_KEY come from local.properties (gitignored), or the
// environment for CI. Empty means "not configured": the app then runs local-only. A Gradle
// property (`-PCONVEX_URL=...`) wins over both, for one build only: the device harness points a
// debug build at a local backend without touching local.properties, which release.sh reads.
val localProperties =
    Properties().apply {
        rootProject.file("local.properties").takeIf { it.exists() }?.inputStream()?.use(::load)
    }

fun setting(key: String): String = (findProperty(key) as String?) ?: localProperties.getProperty(key) ?: System.getenv(key) ?: ""

android {
    namespace = "com.taskrx.mobile"
    compileSdk = 36

    defaultConfig {
        applicationId = "com.taskrx.mobile"
        minSdk = 33
        targetSdk = 34
        // scripts/release.sh passes both. Android only installs an update whose versionCode is higher.
        versionCode = (findProperty("versionCode") as String?)?.toInt() ?: 1
        versionName = (findProperty("versionName") as String?) ?: "0.1.0"

        buildConfigField("String", "CONVEX_URL", "\"${setting("CONVEX_URL")}\"")
        buildConfigField("String", "CLERK_PUBLISHABLE_KEY", "\"${setting("CLERK_PUBLISHABLE_KEY")}\"")
        // Clerk's own request log (status and body; tokens, cookies and auth headers redacted, but
        // account details are not). Debug builds only, and only on -PCLERK_DEBUG=true.
        buildConfigField("boolean", "CLERK_DEBUG", "false")
    }

    // Upload key for release builds. All four values come from local.properties or the environment;
    // if any is missing the release build is left unsigned (CI and the gate still assemble it).
    val releaseSigning =
        listOf("RELEASE_STORE_FILE", "RELEASE_STORE_PASSWORD", "RELEASE_KEY_ALIAS", "RELEASE_KEY_PASSWORD")
            .associateWith(::setting)
    val releaseSigningConfigured = releaseSigning.values.all { it.isNotEmpty() }

    signingConfigs {
        if (releaseSigningConfigured) {
            create("release") {
                storeFile = file(releaseSigning.getValue("RELEASE_STORE_FILE"))
                storePassword = releaseSigning.getValue("RELEASE_STORE_PASSWORD")
                keyAlias = releaseSigning.getValue("RELEASE_KEY_ALIAS")
                keyPassword = releaseSigning.getValue("RELEASE_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        debug {
            buildConfigField("boolean", "CLERK_DEBUG", "${findProperty("CLERK_DEBUG") == "true"}")
        }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            if (releaseSigningConfigured) signingConfig = signingConfigs.getByName("release")
        }
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    testOptions {
        unitTests {
            // Robolectric needs the merged manifest and resources on the classpath.
            isIncludeAndroidResources = true
            all {
                // The same zone :core's suite pins, so day-bucketed reads mean the
                // same thing under test as they do in the shared rules' tests.
                it.jvmArgs("-Duser.timezone=UTC")
                it.systemProperty(
                    "jna.library.path",
                    project(":core").layout.buildDirectory.dir("rust-host").get().asFile.absolutePath,
                )
                // Keep UniFFI/JNA bindings in the parent classloader so multiple
                // Robolectric sandboxes (e.g. @Config(application = ...)) share the
                // single registered native callback vtable and handle map.
                it.systemProperty(
                    "org.robolectric.packagesToNotAcquire",
                    "uniffi.,com.sun.jna.",
                )
            }
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

tasks.withType<Test>().configureEach {
    dependsOn(":core:buildHostRustCore")
}

dependencies {
    implementation(project(":core"))
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.material3)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.navigation.compose)
    implementation(libs.androidx.lifecycle.viewmodel.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.kotlinx.serialization.json)
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.room.runtime)
    implementation(libs.room.ktx)
    implementation(libs.androidx.work.runtime)
    implementation(libs.androidx.core.ktx)
    implementation(libs.convex.mobile)
    implementation(libs.jna) { artifact { type = "aar" } }
    implementation(libs.clerk.android.api)
    ksp(libs.room.compiler)

    testImplementation(libs.junit4)
    testImplementation(libs.jna)
    testImplementation(platform(libs.compose.bom))
    testImplementation(libs.compose.ui.test.junit4)
    debugImplementation(platform(libs.compose.bom))
    debugImplementation(libs.compose.ui.test.manifest)
    testImplementation(libs.robolectric)
    testImplementation(libs.androidx.test.core)
    testImplementation(libs.androidx.work.testing)
    testImplementation(libs.kotlinx.coroutines.test)
    testImplementation(kotlin("test-junit"))
}

ksp {
    // A fresh version-1 schema with no migrations to verify (spec phase 3), so
    // there is no exported schema to keep in step.
    arg("room.generateKotlin", "true")
}
