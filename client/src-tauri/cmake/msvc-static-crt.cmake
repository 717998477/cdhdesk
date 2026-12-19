# 由 .cargo/config.toml 通过 CMAKE_TOOLCHAIN_FILE_<target> 引用，作用于用 CMake 构建的 C 依赖（libopus、libaom）。
#
# Rust 端开启了 crt-static（静态 VC 运行时），用 cc 构建的 C 依赖（如 OpenH264）会自动跟随，
# 但 CMake 默认按 /MD（动态运行时）编译。这里让 CMake 构建的库也使用 /MT，
# 与其余代码保持一致，不依赖链接器对 CRT 混用的容错。
set(CMAKE_MSVC_RUNTIME_LIBRARY "MultiThreaded" CACHE STRING "" FORCE)
# libopus 的 CMakeLists 会根据这个选项覆盖 CMAKE_MSVC_RUNTIME_LIBRARY
set(OPUS_STATIC_RUNTIME ON CACHE BOOL "" FORCE)

if(EXISTS "${CMAKE_CURRENT_SOURCE_DIR}/aom/aom_encoder.h")
    # libaom 生成分派表需要 Perl，Git for Windows 自带，但一般不在 PATH 里。
    find_program(AIRHAND_GIT git)
    get_filename_component(GIT_BIN "${AIRHAND_GIT}" DIRECTORY)
    find_program(PERL_EXECUTABLE perl HINTS "${GIT_BIN}/../usr/bin")
    # 和 OpenH264 一样，开发机没有装汇编器时也能构建；发布构建有 NASM。
    find_program(AIRHAND_ASSEMBLER NAMES nasm yasm HINTS ENV NASM_PATH ENV YASM_PATH)
    if(NOT AIRHAND_ASSEMBLER)
        set(AOM_TARGET_CPU generic CACHE STRING "")
    endif()
    set(CONFIG_REALTIME_ONLY 1 CACHE STRING "")
    set(CONFIG_AV1_HIGHBITDEPTH 0 CACHE STRING "")
endif()
