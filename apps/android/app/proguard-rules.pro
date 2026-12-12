# Rules the dependencies do not ship themselves. Room, WorkManager, kotlinx.serialization
# and the Compose/AndroidX libraries carry consumer rules and need nothing here.

# UniFFI bindings are mapped onto the native library by JNA, which reads Structure fields,
# Callback methods and Library interface methods by name via reflection and calls back into Kotlin
# from native code, so none of it may be renamed or removed.
-keep class uniffi.taskrx_core.** { *; }

# JNA's AAR ships no consumer rules; its native dispatch library (libjnidispatch.so) looks up these
# classes and their fields and methods by name through JNI.
-keep class com.sun.jna.** { *; }

# JNA's classes.jar refers to java.awt (Window, Component and so on), which does not exist on Android.
-dontwarn java.awt.**

# ML Kit's bundled firebase-components:16.1.0 consumer rule keeps ComponentRegistrar class names
# without keeping their no-arg constructors. Under AGP 9 / R8 full mode, R8 strips <init>() from
# BarcodeRegistrar, VisionCommonRegistrar, and CommonComponentRegistrar, so MlKitInitProvider's
# reflective discovery skips them and BarcodeScanning.getClient() crashes at runtime.
-keep class * implements com.google.firebase.components.ComponentRegistrar {
    public <init>();
    public java.util.List getComponents();
}
