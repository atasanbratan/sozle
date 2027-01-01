plugins { id("com.android.application") version "9.0.1" }

val abis = mapOf("arm64-v8a" to "aarch64-linux-android", "armeabi-v7a" to "armv7-linux-androideabi", "x86_64" to "x86_64-linux-android")
val libs = layout.buildDirectory.dir("rustLibs")

android {
    namespace = "org.sozle"
    compileSdk = 36
    ndkVersion = "28.2.13676358"
    defaultConfig {
        applicationId = "org.sozle"
        minSdk = 29
        // shortcut: from 35 on Android draws apps behind the system bars, which is untested here; raise it (Google Play needs it) after checking on Android 15+
        targetSdk = 34
        versionCode = 2
        versionName = "0.2.0"
    }
    // one APK per processor type: phones are arm64-v8a, old 32-bit ones armeabi-v7a, emulators x86_64
    splits.abi { isEnable = true; reset(); include(*abis.keys.toTypedArray()) }
    // the debug key: fine for installing yourself, a store needs a real one
    buildTypes.getByName("release") {
        signingConfig = signingConfigs.getByName("debug")
        isMinifyEnabled = true // leaves out the unused part of the Kotlin library
        isShrinkResources = true
        proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
    }
    packaging.resources.excludes += setOf("kotlin/**", "META-INF/**", "DebugProbesKt.bin")
    sourceSets.getByName("main").jniLibs.directories.add(libs.get().asFile.path)
}

val ndk = androidComponents.sdkComponents.ndkDirectory
val rust = abis.map { (abi, target) ->
    val cargo = tasks.register<Exec>("cargo-$abi") {
        workingDir = file("../engine")
        commandLine("cargo", "build", "--release", "--target", target)
        doFirst {
            val clang = ndk.get().file("toolchains/llvm/prebuilt/windows-x86_64/bin/${target.replace("armv7-", "armv7a-")}29-clang.cmd").asFile.path
            environment("CARGO_TARGET_${target.uppercase().replace('-', '_')}_LINKER", clang)
        }
    }
    tasks.register<Copy>("rust-$abi") {
        dependsOn(cargo)
        from("../engine/target/$target/release/libsozle.so")
        into(libs.map { it.dir(abi) })
    }
}
tasks.named("preBuild") { dependsOn(rust) }
