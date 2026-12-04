package sh.transom.settings

/**
 * A library the app ships, or a family of them released together: its [name], the Maven [groups]
 * its modules are published under, where `androidx.*` stands for every group under `androidx`, and
 * its [license], whose text is at [url].
 */
data class Library(
    val name: String,
    val groups: List<String>,
    val license: String,
    val url: String,
)

/**
 * Every library in the release build, kept by hand. LicensesTest compares it with the modules the
 * release build resolves, so a dependency added or removed without a change here fails the build.
 */
val LIBRARIES =
    listOf(
        Library("AndroidX and Jetpack Compose", listOf("androidx.*"), APACHE, APACHE_URL),
        Library(
            "commonmark-java",
            listOf("org.commonmark"),
            "BSD 2-Clause License",
            "https://github.com/commonmark/commonmark-java/blob/main/LICENSE.txt",
        ),
        Library("AutoValue annotations", listOf("com.google.auto.value"), APACHE, APACHE_URL),
        Library("Checker Framework qualifiers", listOf("org.checkerframework"), MIT, MIT_URL),
        Library("Dagger", listOf("com.google.dagger"), APACHE, APACHE_URL),
        Library("Error Prone annotations", listOf("com.google.errorprone"), APACHE, APACHE_URL),
        Library(
            "Firebase Cloud Messaging",
            listOf("com.google.firebase", "com.google.android.datatransport"),
            APACHE,
            APACHE_URL,
        ),
        // Firebase Cloud Messaging reaches FCM through these, which Google publishes under the
        // SDK's own terms rather than an open-source license.
        Library(
            "Google Play services",
            listOf("com.google.android.gms"),
            "Android Software Development Kit License",
            "https://developer.android.com/studio/terms",
        ),
        Library("Guava", listOf("com.google.guava"), APACHE, APACHE_URL),
        Library(
            "Jakarta Dependency Injection",
            listOf("jakarta.inject", "javax.inject"),
            APACHE,
            APACHE_URL,
        ),
        Library("JetBrains Java Annotations", listOf("org.jetbrains"), APACHE, APACHE_URL),
        Library("JSpecify", listOf("org.jspecify"), APACHE, APACHE_URL),
        Library("JSR 305 annotations", listOf("com.google.code.findbugs"), APACHE, APACHE_URL),
        Library("Kotlin", listOf("org.jetbrains.kotlin"), APACHE, APACHE_URL),
        Library(
            "kotlinx.coroutines and kotlinx.serialization",
            listOf("org.jetbrains.kotlinx"),
            APACHE,
            APACHE_URL,
        ),
        Library(
            "OkHttp and Okio",
            listOf("com.squareup.okhttp3", "com.squareup.okio"),
            APACHE,
            APACHE_URL,
        ),
        Library("ZXing", listOf("com.google.zxing"), APACHE, APACHE_URL),
    )

private const val APACHE = "Apache License 2.0"
private const val APACHE_URL = "https://www.apache.org/licenses/LICENSE-2.0"
private const val MIT = "MIT License"
private const val MIT_URL = "https://opensource.org/licenses/MIT"
