==============================================================
 MD_Player - 사용한 구성 요소와 라이선스
==============================================================

--------------------------------------------------------------
 1. 구성 요소
--------------------------------------------------------------

A. MD_Player 본체 (MD_Player.exe)
   저작권: Copyright (C) 2026 MatDol
   배포 조건: GNU General Public License v3 (GPL-3.0.txt), 무료 배포
              이 프로그램은 어떠한 보증도 없이 제공됩니다.
   소스 코드: 배포 폴더의 source\ 안의 zip 파일

B. 재생 엔진: libmpv-2.dll (mpv, 내부에 FFmpeg 포함)
   받은 곳: https://github.com/shinchiro/mpv-winbuild-cmake
   버전: 20261210
   라이선스: GPLv3
     - mpv 소스: https://github.com/mpv-player/mpv
     - FFmpeg 소스: https://ffmpeg.org/download.html
     - 빌드 스크립트: https://github.com/shinchiro/mpv-winbuild-cmake

C. vulkan-1.dll (Vulkan 로더)
   받은 곳: https://vulkan.lunarg.com/sdk/home#windows (Vulkan Runtime)
   버전: 1.4.370.0
   라이선스: Apache-2.0 (Vulkan-Loader-LICENSE.txt, VulkanRT-License.txt)
   소스: https://github.com/KhronosGroup/Vulkan-Loader

D. Rust 라이브러리 (MD_Player.exe 안에 포함됨)
   libmpv2 / libmpv2-sys   LGPL-2.1   (crates.io 표기)
   windows                 MIT OR Apache-2.0
   image 와 하위 JPEG 라이브러리(zune-jpeg 등)   MIT OR Apache-2.0 (또는 Zlib)
   전체 목록은 소스 폴더에서 아래 명령으로 확인할 수 있습니다.
     cargo install cargo-license
     cargo license

E. 선택 구성 요소 (자막 번역, 사용자가 프로그램 안에서 직접 내려받음)
   llama.cpp                MIT              https://github.com/ggml-org/llama.cpp
   NVIDIA CUDA 런타임 DLL   NVIDIA CUDA Toolkit EULA
   Tencent Hy-MT3 모델      Apache-2.0       https://huggingface.co/collections/tencent/hy-mt3

F. 선택 구성 요소 (자막 자동 생성)
   기본 배포본에는 들어 있지 않으며, 사용자가 프로그램의 "구성 요소 관리"
   창에서 원래 배포처로부터 직접 내려받습니다.
     엔진   https://github.com/ggml-org/whisper.cpp (b5907, MIT)
            CUDA 빌드에 든 NVIDIA DLL 은 NVIDIA 의 사용 조건을 따릅니다.
     모델   https://huggingface.co/ggerganov/whisper.cpp
     VAD    https://huggingface.co/ggml-org/whisper-vad
     ffmpeg https://www.gyan.dev/ffmpeg/builds/ (essentials 빌드, GPLv3)

G. 선택 구성 요소 (자막 자동 생성 - Transcribe)
   기본 배포본에는 들어 있지 않으며, 사용자가 "구성 요소 관리" 창에서
   직접 내려받습니다.
     실행기  https://github.com/CrispStrobe/CrispASR (v0.8.61, MIT)
             CUDA 빌드에 든 NVIDIA DLL 은 NVIDIA 의 사용 조건을 따릅니다.
     모델    Cohere Transcribe 2 / Transcribe 2 Nano (Apache-2.0)
             원본  https://huggingface.co/CohereLabs/cohere-transcribe-2.0
                   https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano
             GGUF 변환본  https://huggingface.co/cstr

H. 선택 구성 요소 (YouTube 재생)
   기본 배포본에는 들어 있지 않으며, 사용자가 프로그램의 "구성 요소 관리"
   창에서 원래 배포처로부터 직접 내려받습니다.
     yt-dlp  https://github.com/yt-dlp/yt-dlp  (본체는 Unlicense.
             Windows 실행 파일에는 다른 라이선스(GPLv3+ 포함)의 구성 요소가
             함께 들어 있습니다)
     deno    https://github.com/denoland/deno  (MIT)

--------------------------------------------------------------
 2. 이 폴더의 라이선스 전문
--------------------------------------------------------------
  GPL-3.0.txt          GNU General Public License v3
                       (MD_Player, libmpv-2.dll)
  LGPL-2.1.txt         GNU Lesser General Public License v2.1
                       (libmpv2 Rust 라이브러리)
  whisper.cpp-MIT.txt  whisper.cpp 의 MIT 라이선스
  CrispASR-MIT.txt     CrispASR 의 MIT 라이선스
  Vulkan-Loader-LICENSE.txt
                       Vulkan 로더의 Apache-2.0 라이선스 (vulkan-1.dll)
  VulkanRT-License.txt Vulkan Runtime 의 라이선스 안내 (vulkan-1.dll)
