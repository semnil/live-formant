cmake_minimum_required(VERSION 3.25)
if(APPLE OR CMAKE_HOST_APPLE)
  set(CMAKE_OSX_DEPLOYMENT_TARGET "13.0" CACHE STRING "Minimum macOS")
endif()
execute_process(COMMAND cargo metadata --format-version 1 --no-deps --locked --offline
  WORKING_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}" OUTPUT_VARIABLE metadata COMMAND_ERROR_IS_FATAL ANY)
string(JSON version GET "${metadata}" packages 0 version)
if(NOT version MATCHES "^[0-9]+[.][0-9]+[.][0-9]+$")
  message(FATAL_ERROR "Expected a numeric major.minor.patch version")
endif()
project(LiveFormant VERSION "${version}" LANGUAGES C CXX)
set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS Cargo.toml)
if(PROJECT_VERSION_MAJOR GREATER 65535 OR PROJECT_VERSION_MINOR GREATER 255 OR PROJECT_VERSION_PATCH GREATER 255)
  message(FATAL_ERROR "Version does not fit the Audio Component version field")
endif()
math(EXPR component_version "(${PROJECT_VERSION_MAJOR} << 16) | (${PROJECT_VERSION_MINOR} << 8) | ${PROJECT_VERSION_PATCH}")
if(APPLE)
  enable_language(OBJCXX)
endif()
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_VISIBILITY_PRESET hidden)
set(CMAKE_VISIBILITY_INLINES_HIDDEN ON)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)
set(out "${CMAKE_BINARY_DIR}/plugins")
include(cmake/Kits.cmake)
set(vst "${LF_SDK_DIR}/vst3")
set(au "${LF_SDK_DIR}/au")
set(clap "${LF_SDK_DIR}/clap")
set(SMTG_ENABLE_VST3_PLUGIN_EXAMPLES OFF CACHE BOOL "")
set(SMTG_ENABLE_VSTGUI_SUPPORT OFF CACHE BOOL "")
set(SMTG_CREATE_PLUGIN_LINK OFF CACHE BOOL "")
set(SMTG_ENABLE_VST3_HOSTING_EXAMPLES ON CACHE BOOL "")
add_subdirectory("${vst}" sdk EXCLUDE_FROM_ALL)

set(native "${PROJECT_SOURCE_DIR}/native")
set(cargo "${CMAKE_BINARY_DIR}/cargo")
set(cargo_args build --locked --release --jobs 2)

function(plugin_files target)
  if(CMAKE_GENERATOR MATCHES "^Ninja")
    # Disable Ninja restat for these rules. Its recorded time can mask a
    # file replaced by an older copy. Each command writes all its outputs.
    set_source_files_properties(${ARGN} PROPERTIES SYMBOLIC TRUE)
  endif()
  add_custom_target(${target} ALL DEPENDS ${ARGN})
endfunction()

function(stage_file source dest)
  get_filename_component(directory "${dest}" DIRECTORY)
  add_custom_command(OUTPUT "${dest}"
    COMMAND ${CMAKE_COMMAND} -E make_directory "${directory}"
    COMMAND ${CMAKE_COMMAND} -E copy "${source}" "${dest}"
    DEPENDS "${source}" VERBATIM)
endfunction()

function(notice name source)
  set(dest "${out}/Licenses/${name}.txt")
  stage_file("${source}" "${dest}")
  set(notices ${notices} "${dest}" PARENT_SCOPE)
endfunction()
notice(Live-Formant "${PROJECT_SOURCE_DIR}/LICENSE")
notice(CLAP "${clap}/LICENSE")
notice(VST3 "${vst}/LICENSE.txt")
if(APPLE AND CMAKE_SYSTEM_PROCESSOR STREQUAL "arm64")
  set(arch aarch64-apple-darwin)
  set(platform "-framework AppKit" "-framework CoreGraphics" "-framework CoreFoundation" "-framework Security" "-framework SystemConfiguration" "-framework Foundation")
  set(entry macmain)
  set(editor "${native}/editor.mm")
  set_source_files_properties(${editor} PROPERTIES COMPILE_OPTIONS "-fobjc-arc")
  add_library(lf_native STATIC ${editor})
  target_compile_definitions(lf_native PRIVATE LFPanel=LFClapPanel LFItem=LFClapItem)
  set(clap_lib liblive_formant.dylib)
  set(clap_deps lf_native)
  set(clap_env "MACOSX_DEPLOYMENT_TARGET=${CMAKE_OSX_DEPLOYMENT_TARGET}" "LF_NATIVE_LIB_DIR=$<TARGET_FILE_DIR:lf_native>")
  # Keep Rust's profiler and Apple's Clang profiler in separate images.
  set(LF_COVERAGE OFF CACHE STRING "Coverage for the macOS test build (OFF, RUST or NATIVE)")
  if(LF_COVERAGE STREQUAL "RUST")
    set(profile_env "RUSTFLAGS=-C instrument-coverage" "CARGO_PROFILE_RELEASE_LTO=off")
    set(engine_prefix ${CMAKE_COMMAND} -E env ${profile_env})
    list(APPEND clap_env ${profile_env})
    # The C++ linker needs the profiler from the same toolchain as the static library.
    execute_process(COMMAND rustc --print target-libdir --target ${arch}
      WORKING_DIRECTORY "${PROJECT_SOURCE_DIR}"
      OUTPUT_VARIABLE rust_libs OUTPUT_STRIP_TRAILING_WHITESPACE COMMAND_ERROR_IS_FATAL ANY)
    file(GLOB rust_profiler "${rust_libs}/libprofiler_builtins-*.rlib")
    list(LENGTH rust_profiler profile_count)
    if(NOT profile_count EQUAL 1)
      message(FATAL_ERROR "Expected one Rust profiler runtime in ${rust_libs}")
    endif()
  elseif(LF_COVERAGE AND NOT LF_COVERAGE STREQUAL "NATIVE")
    message(FATAL_ERROR "Set LF_COVERAGE to OFF, RUST or NATIVE")
  endif()
  notice(AudioUnitSDK "${au}/LICENSE.txt")
elseif(WIN32 AND MSVC AND CMAKE_SIZEOF_VOID_P EQUAL 8)
  set(arch x86_64-pc-windows-msvc)
  notice(Windows-Rust "${native}/Windows-Rust.txt")
  set(entry dllmain)
  set(platform comctl32 shell32 ws2_32 bcrypt userenv ntdll advapi32 kernel32 user32 gdi32 ole32 oleaut32 d2d1 dwrite uiautomationcore windowsapp runtimeobject)
  set(clap_lib live_formant.dll)
  set(core_features --features native)
else()
  message(FATAL_ERROR "Build on Apple silicon macOS or Windows x64 MSVC")
endif()
plugin_files(licenses ${notices})
list(APPEND cargo_args --target ${arch})
set(core_lib "${cargo}/${arch}/release/${CMAKE_STATIC_LIBRARY_PREFIX}live_formant${CMAKE_STATIC_LIBRARY_SUFFIX}")
add_custom_target(engine
  COMMAND ${engine_prefix} cargo ${cargo_args} ${core_features} --target-dir "${cargo}"
  WORKING_DIRECTORY "${PROJECT_SOURCE_DIR}" BYPRODUCTS "${core_lib}" VERBATIM)

function(package target ext binary)
  set(dest "${out}/Live Formant.${ext}")
  if(APPLE)
    if(ext STREQUAL "component")
      set(registration "<key>AudioComponents</key><array><dict>
      <key>name</key><string>semnil: Live Formant</string>
      <key>description</key><string>Live Formant</string>
      <key>manufacturer</key><string>Smnl</string>
      <key>type</key><string>aufx</string>
      <key>subtype</key><string>LvFm</string>
      <key>factoryFunction</key><string>LiveFormantFactory</string>
      <key>version</key><integer>${component_version}</integer>
      <key>sandboxSafe</key><true/></dict></array>")
    endif()
    set(plist "${CMAKE_BINARY_DIR}/${ext}.plist")
    configure_file(cmake/Info.plist.in "${plist}" @ONLY)
    set(info "${dest}/Contents/Info.plist")
    set(executable "${dest}/Contents/MacOS/Live Formant")
    set(signature "${dest}/Contents/_CodeSignature/CodeResources")
    if(CMAKE_GENERATOR MATCHES "^Ninja")
      # Signing changes the executable as well as CodeResources. Keep both
      # as outputs so Ninja never sees a command modifying its own input.
      add_custom_command(OUTPUT "${executable}" "${info}" "${signature}"
        COMMAND ${CMAKE_COMMAND} -E make_directory "${dest}/Contents/MacOS"
        COMMAND ${CMAKE_COMMAND} -E copy "${plist}" "${info}"
        COMMAND ${CMAKE_COMMAND} -E copy "${binary}" "${executable}"
        COMMAND codesign --force --sign - "${dest}"
        DEPENDS "${binary}" "${plist}" VERBATIM)
    else()
      # Make only touches secondary outputs of a multi-output rule. Give
      # each file its own timestamp check and sign after both copies.
      stage_file("${plist}" "${info}")
      stage_file("${binary}" "${executable}")
      add_custom_command(OUTPUT "${signature}"
        COMMAND codesign --force --sign - "${dest}"
        # codesign writes the executable too. Keep CodeResources at least as new.
        COMMAND ${CMAKE_COMMAND} -E touch_nocreate "${signature}"
        DEPENDS "${info}" "${executable}" VERBATIM)
    endif()
    plugin_files(${target} "${info}" "${executable}" "${signature}")
  else()
    if(ext STREQUAL "vst3")
      set(dest "${dest}/Contents/x86_64-win/Live Formant.vst3")
    endif()
    stage_file("${binary}" "${dest}")
    plugin_files(${target} "${dest}")
  endif()
endfunction()

set(clap_binary "${cargo}-clap/${arch}/release/${clap_lib}")
add_custom_target(clap_module
  COMMAND ${CMAKE_COMMAND} -E env ${clap_env} cargo ${cargo_args} --features clap,native --target-dir "${cargo}-clap"
  WORKING_DIRECTORY "${PROJECT_SOURCE_DIR}" DEPENDS ${clap_deps} BYPRODUCTS "${clap_binary}" VERBATIM)
package(live_clap clap "${clap_binary}")
add_dependencies(live_clap clap_module)

add_library(vst_module MODULE native/vst.cpp "${vst}/public.sdk/source/main/${entry}.cpp" ${editor})
set_target_properties(vst_module PROPERTIES OUTPUT_NAME live_vst)
add_dependencies(vst_module engine)
target_compile_definitions(vst_module PRIVATE LFPanel=LFVstPanel LFItem=LFVstItem RELEASE=1 LF_VERSION="${PROJECT_VERSION}")
target_include_directories(vst_module PRIVATE "${vst}")
target_link_libraries(vst_module PRIVATE sdk "${core_lib}" ${platform})
if(APPLE)
  target_link_options(vst_module PRIVATE "LINKER:-exported_symbols_list,${vst}/public.sdk/source/main/macexport.exp")
endif()
package(live_vst vst3 "$<TARGET_FILE:vst_module>")
if(APPLE)
  file(GLOB kit_sources CONFIGURE_DEPENDS "${au}/src/AudioUnitSDK/*.cpp")
  add_library(au_sdk STATIC ${kit_sources})
  target_include_directories(au_sdk PUBLIC "${au}/include")
  target_compile_features(au_sdk PUBLIC cxx_std_23)
  add_library(au_module MODULE native/au.mm ${editor})
  set_target_properties(au_module PROPERTIES OUTPUT_NAME live_au OBJCXX_STANDARD 23)
  target_compile_options(au_module PRIVATE -fobjc-arc)
  target_compile_definitions(au_module PRIVATE LFPanel=LFAuPanel LFItem=LFAuItem)
  target_link_libraries(au_module PRIVATE au_sdk "${core_lib}" ${platform} "-framework AudioToolbox" "-framework CoreAudio" "-framework CoreServices" "-framework Accelerate" "-framework CoreAudioKit")
  target_link_options(au_module PRIVATE "LINKER:-exported_symbol,_LiveFormantFactory")
  add_dependencies(au_module engine)
  package(live_au component "$<TARGET_FILE:au_module>")
endif()
include(CTest)
if(BUILD_TESTING)
  include(cmake/Tests.cmake)
endif()

if(APPLE AND BUILD_TESTING AND LF_COVERAGE)
  foreach(target vst_module au_module lf_au_errors)
    if(LF_COVERAGE STREQUAL "RUST")
      target_link_libraries(${target} PRIVATE ${rust_profiler})
    else()
      target_compile_options(${target} PRIVATE -fprofile-instr-generate -fcoverage-mapping)
      target_link_options(${target} PRIVATE -fprofile-instr-generate)
    endif()
  endforeach()
endif()
