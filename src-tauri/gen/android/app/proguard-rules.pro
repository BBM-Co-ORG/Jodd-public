# Add project specific ProGuard rules here.
# You can control the set of applied configuration files using the
# proguardFiles setting in build.gradle.
#
# For more details, see
#   http://developer.android.com/guide/developing/tools/proguard.html

# If your project uses WebView with JS, uncomment the following
# and specify the fully qualified class name to the JavaScript interface
# class:
#-keepclassmembers class fqcn.of.javascript.interface.for.webview {
#   public *;
#}

# Uncomment this to preserve the line number information for
# debugging stack traces.
#-keepattributes SourceFile,LineNumberTable

# If you keep the line number information, uncomment this to
# hide the original source file name.
#-renamesourcefileattribute SourceFile
# Background AI jobs (spec 2026-12-14 §7.2). The service is named only in the
# manifest and the plugin is reached only over JNI by name, so R8 sees no
# caller in Kotlin (gotcha #31: a release build is not the debug program).
# Tauri's own rules keep @TauriPlugin commands; these say it for Jodd's two
# classes outright.
-keep class co.bbmedia.jodd.JobsService { *; }
-keep class co.bbmedia.jodd.JobsPlugin { *; }
