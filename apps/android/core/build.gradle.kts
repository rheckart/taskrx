plugins {
    alias(libs.plugins.kotlin.jvm)
    alias(libs.plugins.kotlin.serialization)
    alias(libs.plugins.kover)
}

kotlin {
    jvmToolchain(17)
}

dependencies {
    implementation(libs.kotlinx.serialization.json)
    compileOnly(libs.jna)

    testImplementation(kotlin("test"))
    testImplementation(libs.junit.jupiter)
    testImplementation(libs.jna)
    testRuntimeOnly(libs.junit.platform.launcher)
}

val hostLibName =
    when {
        System.getProperty("os.name").lowercase().contains("mac") -> "libtaskrx_core.dylib"
        System.getProperty("os.name").lowercase().contains("win") -> "taskrx_core.dll"
        else -> "libtaskrx_core.so"
    }
val rustCoreDir = rootProject.projectDir.resolve("../../packages/core").canonicalFile
val rustHostDir = layout.buildDirectory.dir("rust-host")

val buildHostRustCore by tasks.registering(Exec::class) {
    description = "Builds packages/core for the host JVM test runner."
    workingDir = rustCoreDir
    inputs.dir(rustCoreDir.resolve("src"))
    inputs.file(rustCoreDir.resolve("Cargo.toml"))
    inputs.file(rustCoreDir.resolve("Cargo.lock"))
    inputs.file(rustCoreDir.resolve("uniffi.toml"))
    outputs.file(rustHostDir.map { it.file(hostLibName) })
    val cargoPath = file("${System.getProperty("user.home")}/.cargo/bin/cargo")
    val cargo = if (cargoPath.exists()) cargoPath.absolutePath else "cargo"
    val outDir = rustHostDir.get().asFile.absolutePath
    commandLine(
        "sh",
        "-c",
        "\"$cargo\" build --release --lib && mkdir -p \"$outDir\" && cp \"target/release/$hostLibName\" \"$outDir/$hostLibName\"",
    )
}

tasks.test {
    useJUnitPlatform()
    dependsOn(buildHostRustCore)
    systemProperty("jna.library.path", rustHostDir.get().asFile.absolutePath)
    // archive/expo-rn:packages/shared runs vitest at TZ=UTC (vitest.config.ts); the ported
    // suite must see the same zone so the DST cases mean the same thing.
    systemProperty("user.timezone", "UTC")
    jvmArgs("-Duser.timezone=UTC")
}

kover {
    reports {
        filters {
            includes {
                classes("com.taskrx.core.*")
            }
            excludes {
                classes(
                    "uniffi.*",
                    // Convex wire-JSON DTOs annotated @Serializable carry compiler-generated
                    // SerializationConstructorMarker bitmask branches; their decoders and
                    // converters live on ServerDocs / ServerDocsKt and remain 100% gated.
                    "com.taskrx.core.sync.ServerReminder*",
                    "com.taskrx.core.sync.ServerInstance*",
                    "com.taskrx.core.sync.ServerNotice*",
                    "com.taskrx.core.sync.ServerWatchedSource*",
                )
            }
        }

        verify {
            rule {
                minBound(100, kotlinx.kover.gradle.plugin.dsl.CoverageUnit.LINE)
                minBound(100, kotlinx.kover.gradle.plugin.dsl.CoverageUnit.BRANCH)
            }
        }
    }
}
