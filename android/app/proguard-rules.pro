# Rust 核心按名字找 JNI 方法（Java_app_airhand_android_core_Native_*）
-keep class app.airhand.android.core.Native { *; }
-keepclasseswithmembernames class * {
    native <methods>;
}

# LSPosed 现代 libxposed API 模块入口由 META-INF/xposed/java_init.list 按类名加载；API 由 LSPosed 运行时提供
-keep class app.airhand.android.xposed.** { *; }
-keep,allowoptimization,allowobfuscation public class * extends io.github.libxposed.api.XposedModule {
    public <init>();
}
-adaptresourcefilecontents META-INF/xposed/java_init.list
-dontwarn io.github.libxposed.**
