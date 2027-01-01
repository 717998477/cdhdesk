pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
        // 镜像：GitHub 的构建机拉 Maven Central / 插件门户时经常被限流（429），这一份顶上
        maven("https://maven.aliyun.com/repository/gradle-plugin")
        maven("https://maven.aliyun.com/repository/public")
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
        maven("https://maven.aliyun.com/repository/public")
        maven("https://maven.aliyun.com/repository/google")
        // LSPosed / Xposed 模块编译用的 API（compileOnly，不打进 APK）
        maven("https://api.xposed.info/")
    }
}

rootProject.name = "airhand-android"
include(":app")
