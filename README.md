# MD_Player

Rust와 libmpv로 만든 Windows용 무료 동영상 플레이어입니다.

## 주요 기능

- **다양한 형식 재생**: libmpv(FFmpeg 포함) 엔진 사용
- **재생 목록**: 여러 목록을 탭으로 관리, 이어보기 지원
- **YouTube 재생**: 주소를 열어 바로 재생 (구성 요소 내려받기 필요)
- **자막**: 외부 자막 자동 불러오기, 글꼴·색·싱크 조절
- **자막 자동 생성**: Whisper 또는 Transcribe 2.0 (구성 요소 내려받기 필요)
- **자막 번역**: 내 PC에서 동작하는 번역 모델 사용 (구성 요소 내려받기 필요)
- **화면 구성**: 컨트롤 바 디자인 선택, 탐색 위치 미리 보기
- **편의 기능**: 단축키 변경, 스크린샷, 영상 정보 표시, 탐색기 연동

## 실행 환경

- Windows 10 / 11 (64비트)
- 자막 생성·번역은 NVIDIA 그래픽카드 권장

## 다운로드

오른쪽의 **Releases**에서 zip 파일을 받아 압축을 푼 뒤 `MD_Player.exe`를 실행하세요.

## 직접 빌드하기

1. [Rust](https://rustup.rs)(MSVC 툴체인)와 Visual Studio C++ 빌드 도구를 설치합니다.
2. [libmpv 개발 파일](https://github.com/shinchiro/mpv-winbuild-cmake/releases)을 받습니다.
3. `libmpv-2.dll`과, 이 DLL로 만든 `mpv.lib`를 한 폴더의 `64` 하위 폴더에 넣습니다. (예: `C:\mpv-sdk\64\`)
4. 환경 변수를 설정하고 터미널을 새로 엽니다: `setx MPV_SOURCE C:\mpv-sdk`
5. `build.bat`을 실행합니다. 결과물은 `target\release\`에 생깁니다.

## 라이선스

Copyright (C) 2026 MatDol

GNU General Public License v3로 배포하며, 어떠한 보증도 제공하지 않습니다.
사용한 구성 요소의 라이선스는 [licenses/README_LICENSES.txt](licenses/README_LICENSES.txt)를 참고하세요.
