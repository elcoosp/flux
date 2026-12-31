// Root plugin declarations: load the Kotlin Gradle plugins once so subprojects
// can apply them via the version catalog without triggering Kotlin 2.5's
// multi-project plugin-load check.
plugins {
    alias(libs.plugins.android.application) apply false
    alias(libs.plugins.kotlin.jvm) apply false
    alias(libs.plugins.kotlin.compose) apply false
}
