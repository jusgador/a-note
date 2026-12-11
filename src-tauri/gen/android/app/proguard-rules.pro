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

# Called only from Rust through JNI (android_biometric.rs, android_keystore.rs,
# android_fido2.rs, android_export.rs, picked_file.rs, commands.rs, lan/commands.rs, lan/qr.rs):
# R8 sees no caller and would strip or rename these methods in the release build. A debug build
# has no R8, so a missing rule shows only in the installed app; src/android_keep_tests.rs checks
# that every class Rust calls has its `public static *;` kept here.
-keep class com.ricardo.anote.AttachmentExport {
  public static *;
}
-keep class com.ricardo.anote.BiometricHelper {
  public static *;
}
-keep class com.ricardo.anote.LocalSecretCipher {
  public static *;
}
-keep class com.ricardo.anote.Fido2Helper {
  public static *;
}
-keep class com.ricardo.anote.PickedFile {
  public static *;
}
-keepclassmembers class com.ricardo.anote.MainActivity {
  public static *;
}
-keep class com.ricardo.anote.QrScanner {
  public static *;
}
