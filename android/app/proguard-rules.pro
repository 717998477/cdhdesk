# Rust 核心按名字找 JNI 方法（Java_app_airhand_android_core_Native_*）
-keep class app.airhand.android.core.Native { *; }
-keepclasseswithmembernames class * {
    native <methods>;
}

# LSPosed 模块入口由 assets/xposed_init 按类名加载；Xposed API 由 LSPosed 在运行时提供
-keep class app.airhand.android.xposed.** { *; }
-keep class de.robv.android.xposed.** { *; }
-dontwarn de.robv.android.xposed.**
