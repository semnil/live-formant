set(LF_SDK_DIR "${CMAKE_BINARY_DIR}/kits" CACHE PATH "Location of unpacked SDKs")
function(kit name repo revision hash)
  set(dest "${LF_SDK_DIR}/${name}")
  if(EXISTS "${dest}/LICENSE.txt" OR EXISTS "${dest}/LICENSE")
    return()
  endif()
  set(download "${CMAKE_BINARY_DIR}/archives")
  file(MAKE_DIRECTORY "${download}")
  set(archive "${download}/${revision}.tar.gz")
  file(DOWNLOAD "https://codeload.github.com/${repo}/tar.gz/${revision}" "${archive}"
    TLS_VERIFY ON EXPECTED_HASH "SHA256=${hash}")
  file(ARCHIVE_EXTRACT INPUT "${archive}" DESTINATION "${download}")
  get_filename_component(base "${repo}" NAME)
  file(COPY "${download}/${base}-${revision}/" DESTINATION "${dest}")
endfunction()
kit(vst3 steinbergmedia/vst3sdk 3cdf9ca5d1f5b1b21e0a86832aa4abe55607bd96
    fbc6e6f713cd3644ab9440496a75ce714e2ad435dbdd38825fe8834f31456fb6)
kit(vst3/base steinbergmedia/vst3_base fcf9da0bd27a16f7f03773a3a39822f28f5c8477
    3753d45a79b5e324c2843d74a18c8f1117fe0b1118fa9312658aecf6360ec603)
kit(vst3/cmake steinbergmedia/vst3_cmake 054c9143cbb8d47fc4694e473f2ee3b4d951a8f5
    d8bddb3d87d66b5078e803d271ef82ba51bc74f941e0ca8256e7145950db409e)
kit(vst3/pluginterfaces steinbergmedia/vst3_pluginterfaces 4f547e8e102b47de4a8b8aaf343c73b700786372
    ee70777eebb8450fc04fae2a6dd452f723d12bfb8222af443b8c1f8a9259089a)
kit(vst3/public.sdk steinbergmedia/vst3_public_sdk 586dc5e6c8012c3e4b01c79389375cbe96bdb1da
    71319491b771068b8e2c5374c22830a339677e9d54c4cd33af4a0aa210e4c838)
if(APPLE)
  kit(au apple/AudioUnitSDK bd98b31feff57a15989fcfab4cd86dc63382b1ac
    163dc32422c4df153062fb93be1dbc5394af20488c973b81fef61fbd5db22f1c)
endif()
kit(clap free-audio/clap e0657772aac32bb40ab383d9bc2e342ee77aab6a
    7e054f79b865752e217165485aa00adfed2b075bb8ec99bac82596d19cf46a3b)
