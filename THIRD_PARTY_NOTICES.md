# 제3자 고지

이 저장소는 아래 프로젝트의 코드를 가져와 고쳐 쓰거나 값을 참고한다. 데이터 고지는 데이터 팩의 `NOTICE-GGG.txt`, `NOTICE-exile-leveling.txt`에 있다. 팩커는 Wiki 판매 자료를 포함할 때 그 고지를 데이터 팩의 `vendor/LICENSE-vendor-data`에 두며, Wiki 데이터 고지는 [데이터 출처 및 라이선스 고지](docs/user/notices.md)에도 있다.

## Pretendard

앱에 [Pretendard 1.3.9](https://github.com/orioncactus/pretendard/tree/v1.3.9) Regular, SemiBold, Bold의 원본 OTF를 내장한다.
저작권 표기와 SIL Open Font License 1.1 전문은 저장소의 `crates/app/assets/fonts/LICENSE.txt`와 배포본의 이 문서 끝에 있다.

## Exile-GPUI 아이콘

실행 파일과 트레이 아이콘(`crates/app/assets/mavens-writ.ico`)은 Path of Exile의 [메이븐의 문서(The Maven's Writ) 원화](https://web.poecdn.com/image/Art/2DItems/Currency/Atlas/MavenKey.png)를 16·32·48픽셀로 변환한 것입니다.
원화의 권리는 Grinding Gear Games에 있습니다. Exile-GPUI 소스 코드의 MIT 또는 Apache-2.0 라이선스는 이 그림에 적용되지 않습니다.

Exile-GPUI는 비공식 팬 프로젝트이며 Grinding Gear Games 및 카카오게임즈와 제휴하거나 공식 승인을 받은 바 없습니다.

## exile-leveling

- 프로젝트: <https://github.com/HeartofPhos/exile-leveling>
- 커밋: `b7b2dd0ed62ae25cf55c74085fa64a1f4d7cf4ba`
- 라이선스: MIT (아래 전문, 원본 `tools/extract/vendor/exile-leveling/LICENSE`)
- 가져온 파일(모두 `tools/extract/vendor/exile-leveling/` 아래):
  - `LICENSE`
  - `common/src/data.ts`, `common/src/types.d.ts`
  - `common/src/route-processing/index.ts`, `common/src/route-processing/types.d.ts`
  - `common/src/route-processing/gems.ts`, `common/src/route-processing/patterns.ts`, `common/src/route-processing/scoped-logger.ts`
  - `common/src/route-processing/fragment/index.ts`, `common/src/route-processing/fragment/language.ts`
  - `common/data/routes/act-1.txt`, `act-2.txt`, `act-3.txt`, `act-4.txt`, `act-5.txt`, `act-6.txt`, `act-7.txt`, `act-8.txt`, `act-9.txt`, `act-10.txt`
  - `common/data/json/areas.json`, `awakened-gem-lookup.json`, `characters.json`, `gem-colours.json`, `gems.json`, `kill-waypoints.json`, `quests.json`, `vaal-gem-lookup.json`
- 고친 곳: 경로 단계에 원문 줄 번호와 처리 직후 지역을 기록하고, 없는 경로를 가리키던 타입 import를 고쳤다. 세부 내용은 추가한 [`NOTICE.md`](tools/extract/vendor/exile-leveling/NOTICE.md)에 적었다.
- `guide/act-1.toml`부터 `guide/act-10.toml`까지는 이 경로 자료에서 변환한 첫 가이드다.

### MIT License

```text
MIT License

Copyright (c) 2025 HeartofPhos

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## poe2-oracle

*   프로젝트: <https://github.com/mttzzz/poe2-oracle>
*   커밋: `25b75b5e5c5e456e1557eacbfc0beaf0f1f472b4`
*   라이선스: MIT OR Apache-2.0 (아래 전문, 원본 `LICENSE-MIT`, `LICENSE-APACHE`)
*   저작권: Copyright (c) 2026 mttzzz

가져온 파일(원본 경로는 `crates/poe2-oracle/src/` 아래이고, 가져온 파일 머리 주석에 같은 출처가 있다):

| 원본 | 이 저장소 |
| --- | --- |
| `platform/game_window.rs` | `crates/platform/src/game.rs` |
| `platform/elevation.rs` | `crates/platform/src/elevation.rs` |
| `platform/win32.rs` | `crates/platform/src/window.rs` |
| `platform/clipboard_poll.rs` | `crates/platform/src/clipboard/` |

### MIT License

```text
MIT License

Copyright (c) 2026 mttzzz

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

### Apache License 2.0

```text
                                 Apache License
                           Version 2.0, January 2004
                        http://www.apache.org/licenses/

   TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION

   1. Definitions.

      "License" shall mean the terms and conditions for use, reproduction,
      and distribution as defined by Sections 1 through 9 of this document.

      "Licensor" shall mean the copyright owner or entity authorized by
      the copyright owner that is granting the License.

      "Legal Entity" shall mean the union of the acting entity and all
      other entities that control, are controlled by, or are under common
      control with that entity. For the purposes of this definition,
      "control" means (i) the power, direct or indirect, to cause the
      direction or management of such entity, whether by contract or
      otherwise, or (ii) ownership of fifty percent (50%) or more of the
      outstanding shares, or (iii) beneficial ownership of such entity.

      "You" (or "Your") shall mean an individual or Legal Entity
      exercising permissions granted by this License.

      "Source" form shall mean the preferred form for making modifications,
      including but not limited to software source code, documentation
      source, and configuration files.

      "Object" form shall mean any form resulting from mechanical
      transformation or translation of a Source form, including but
      not limited to compiled object code, generated documentation,
      and conversions to other media types.

      "Work" shall mean the work of authorship, whether in Source or
      Object form, made available under the License, as indicated by a
      copyright notice that is included in or attached to the work
      (an example is provided in the Appendix below).

      "Derivative Works" shall mean any work, whether in Source or Object
      form, that is based on (or derived from) the Work and for which the
      editorial revisions, annotations, elaborations, or other modifications
      represent, as a whole, an original work of authorship. For the purposes
      of this License, Derivative Works shall not include works that remain
      separable from, or merely link (or bind by name) to the interfaces of,
      the Work and Derivative Works thereof.

      "Contribution" shall mean any work of authorship, including
      the original version of the Work and any modifications or additions
      to that Work or Derivative Works thereof, that is intentionally
      submitted to Licensor for inclusion in the Work by the copyright owner
      or by an individual or Legal Entity authorized to submit on behalf of
      the copyright owner. For the purposes of this definition, "submitted"
      means any form of electronic, verbal, or written communication sent
      to the Licensor or its representatives, including but not limited to
      communication on electronic mailing lists, source code control systems,
      and issue tracking systems that are managed by, or on behalf of, the
      Licensor for the purpose of discussing and improving the Work, but
      excluding communication that is conspicuously marked or otherwise
      designated in writing by the copyright owner as "Not a Contribution."

      "Contributor" shall mean Licensor and any individual or Legal Entity
      on behalf of whom a Contribution has been received by Licensor and
      subsequently incorporated within the Work.

   2. Grant of Copyright License. Subject to the terms and conditions of
      this License, each Contributor hereby grants to You a perpetual,
      worldwide, non-exclusive, no-charge, royalty-free, irrevocable
      copyright license to reproduce, prepare Derivative Works of,
      publicly display, publicly perform, sublicense, and distribute the
      Work and such Derivative Works in Source or Object form.

   3. Grant of Patent License. Subject to the terms and conditions of
      this License, each Contributor hereby grants to You a perpetual,
      worldwide, non-exclusive, no-charge, royalty-free, irrevocable
      (except as stated in this section) patent license to make, have made,
      use, offer to sell, sell, import, and otherwise transfer the Work,
      where such license applies only to those patent claims licensable
      by such Contributor that are necessarily infringed by their
      Contribution(s) alone or by combination of their Contribution(s)
      with the Work to which such Contribution(s) was submitted. If You
      institute patent litigation against any entity (including a
      cross-claim or counterclaim in a lawsuit) alleging that the Work
      or a Contribution incorporated within the Work constitutes direct
      or contributory patent infringement, then any patent licenses
      granted to You under this License for that Work shall terminate
      as of the date such litigation is filed.

   4. Redistribution. You may reproduce and distribute copies of the
      Work or Derivative Works thereof in any medium, with or without
      modifications, and in Source or Object form, provided that You
      meet the following conditions:

      (a) You must give any other recipients of the Work or
          Derivative Works a copy of this License; and

      (b) You must cause any modified files to carry prominent notices
          stating that You changed the files; and

      (c) You must retain, in the Source form of any Derivative Works
          that You distribute, all copyright, patent, trademark, and
          attribution notices from the Source form of the Work,
          excluding those notices that do not pertain to any part of
          the Derivative Works; and

      (d) If the Work includes a "NOTICE" text file as part of its
          distribution, then any Derivative Works that You distribute must
          include a readable copy of the attribution notices contained
          within such NOTICE file, excluding those notices that do not
          pertain to any part of the Derivative Works, in at least one
          of the following places: within a NOTICE text file distributed
          as part of the Derivative Works; within the Source form or
          documentation, if provided along with the Derivative Works; or,
          within a display generated by the Derivative Works, if and
          wherever such third-party notices normally appear. The contents
          of the NOTICE file are for informational purposes only and
          do not modify the License. You may add Your own attribution
          notices within Derivative Works that You distribute, alongside
          or as an addendum to the NOTICE text from the Work, provided
          that such additional attribution notices cannot be construed
          as modifying the License.

      You may add Your own copyright statement to Your modifications and
      may provide additional or different license terms and conditions
      for use, reproduction, or distribution of Your modifications, or
      for any such Derivative Works as a whole, provided Your use,
      reproduction, and distribution of the Work otherwise complies with
      the conditions stated in this License.

   5. Submission of Contributions. Unless You explicitly state otherwise,
      any Contribution intentionally submitted for inclusion in the Work
      by You to the Licensor shall be under the terms and conditions of
      this License, without any additional terms or conditions.
      Notwithstanding the above, nothing herein shall supersede or modify
      the terms of any separate license agreement you may have executed
      with Licensor regarding such Contributions.

   6. Trademarks. This License does not grant permission to use the trade
      names, trademarks, service marks, or product names of the Licensor,
      except as required for reasonable and customary use in describing the
      origin of the Work and reproducing the content of the NOTICE file.

   7. Disclaimer of Warranty. Unless required by applicable law or
      agreed to in writing, Licensor provides the Work (and each
      Contributor provides its Contributions) on an "AS IS" BASIS,
      WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or
      implied, including, without limitation, any warranties or conditions
      of TITLE, NON-INFRINGEMENT, MERCHANTABILITY, or FITNESS FOR A
      PARTICULAR PURPOSE. You are solely responsible for determining the
      appropriateness of using or redistributing the Work and assume any
      risks associated with Your exercise of permissions under this License.

   8. Limitation of Liability. In no event and under no legal theory,
      whether in tort (including negligence), contract, or otherwise,
      unless required by applicable law (such as deliberate and grossly
      negligent acts) or agreed to in writing, shall any Contributor be
      liable to You for damages, including any direct, indirect, special,
      incidental, or consequential damages of any character arising as a
      result of this License or out of the use or inability to use the
      Work (including but not limited to damages for loss of goodwill,
      work stoppage, computer failure or malfunction, or any and all
      other commercial damages or losses), even if such Contributor
      has been advised of the possibility of such damages.

   9. Accepting Warranty or Additional Liability. While redistributing
      the Work or Derivative Works thereof, You may choose to offer,
      and charge a fee for, acceptance of support, warranty, indemnity,
      or other liability obligations and/or rights consistent with this
      License. However, in accepting such obligations, You may act only
      on Your own behalf and on Your sole responsibility, not on behalf
      of any other Contributor, and only if You agree to indemnify,
      defend, and hold each Contributor harmless for any liability
      incurred by, or claims asserted against, such Contributor by reason
      of your accepting any such warranty or additional liability.

   END OF TERMS AND CONDITIONS

   APPENDIX: How to apply the Apache License to your work.

      To apply the Apache License to your work, attach the following
      boilerplate notice, with the fields enclosed by brackets "[]"
      replaced with your own identifying information. (Don't include
      the brackets!)  The text should be enclosed in the appropriate
      comment syntax for the file format. We also recommend that a
      file or class name and description of purpose be included on the
      same "printed page" as the copyright notice for easier
      identification within third-party archives.

   Copyright 2026 mttzzz

   Licensed under the Apache License, Version 2.0 (the "License");
   you may not use this file except in compliance with the License.
   You may obtain a copy of the License at

       http://www.apache.org/licenses/LICENSE-2.0

   Unless required by applicable law or agreed to in writing, software
   distributed under the License is distributed on an "AS IS" BASIS,
   WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
   See the License for the specific language governing permissions and
   limitations under the License.
```

## Exile-UI (Stash-Ninja 배치)

*   프로젝트: <https://github.com/Lailloken/Exile-UI>
*   커밋: `19a110512102b1679468c97dd4698aed25111a21`
*   라이선스: MIT (전문은 아래. 원본 파일 SHA-256 `a339caeef69a71a4e0366a3df51ee788b6f5add877f787c066188996b27f65bf`)
*   저작권: Copyright (c) 2022 Lailloken
*   가져온 파일: `data/global/[stash-ninja] tabs 2.json` → `crates/core/data/stash-ninja/tabs-poe2.json`(`an audience the king`을 `an audience with the king`으로 고침). 앱 실행 파일에 들어간다.
*   참고한 코드: `modules/stash-ninja.ahk`의 탭 표·좌표 규칙·프로필 기본값·시세 종류 표를 `crates/core/src/stash_ninja.rs`에 Rust로 옮겼다.

```text
MIT License

Copyright (c) 2022 Lailloken

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## GPUI(Zed)

*   프로젝트: <https://github.com/zed-industries/zed>
*   가져온 커밋: `b54cc1d0acc8fe3f7581721ee1195516e7581f9d`. 현재 사용하는 [독립 GPUI 저장소](https://github.com/zed-industries/gpui)의 커밋은 루트 `Cargo.toml`의 `gpui` 항목에 있다.
*   라이선스: Apache-2.0 (전문은 위 [Apache License 2.0](#apache-license-20)과 같다. 원본 `LICENSE-APACHE`, `crates/gpui/Cargo.toml`의 `license`). Zed 저장소에는 `NOTICE` 파일이 없다.
*   저작권: Copyright 2022 - 2025 Zed Industries, Inc.

가져온 파일(가져온 파일 머리 주석에 같은 출처가 있다):

| 원본 | 이 저장소 |
| --- | --- |
| `crates/gpui/examples/input.rs` | `crates/app/src/ui/text_input.rs` |

고친 곳: 한 줄 입력 칸 컴포넌트만 남겼다. `actions!`·키 바인딩 대신 `on_key_down`에서 편집 키(지우기·이동·Shift 선택·Home·End·Ctrl+A·Ctrl+C/X/V·Enter)만 처리하고 IME 조합 중에는 IME에 맡긴다. 긴 텍스트용 가로 스크롤(`scroll_x`)과 `ContentMask`를 더했다. 초기값·교체·입력에서 제어 문자를 지우고, 조합이 끝난 `Enter`를 제출 이벤트로 보낸다. 색·크기는 앱 테마와 물리 픽셀 배율을 쓴다. `TextElement`의 요소 단계(배치 요청·커서/선택 사각형 계산·그리기), 마우스 선택, `EntityInputHandler`의 UTF-16 범위 변환은 원본 구조를 따른다.

## Path of Building

*   프로젝트: <https://github.com/PathOfBuildingCommunity/PathOfBuilding>
*   커밋: `3dbca4463c0a59079d9f7f032d8240cf868e09da`
*   라이선스: MIT (아래 전문, 원본 `LICENSE.md`)
*   저작권: Copyright (c) 2016 David Gowor
*   가져온 값: `src/Classes/PassiveTree.lua`의 40칸 궤도 각도 표(`crates/datapack-build/src/tree.rs`가 데이터 팩 `tree/orbits.json` 생성에 사용)

### MIT License

```text
Copyright (c) 2016 David Gowor

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```


## 화면 보정 참고 그림

Grinding Gear Games(GGG)의 한국어 게임 화면을 이미지 생성 도구로 편집해 보정할 영역에 빨간 테두리를 표시했습니다. 두 그림은 앱에 포함된 보정 예시이며 화면 감지에는 쓰지 않습니다.

*   Path of Exile 1 「스킬」 (`crates/app/assets/screen-checks/passive-tree.jpg`)
*   Path of Exile 2 「룬형태 조합」 (`crates/app/assets/screen-checks/runeshaping.jpg`)

## Exile-UI

*   프로젝트: <https://github.com/Lailloken/Exile-UI>
*   커밋: `1562a81f8ed7920fe245637d93ff6829a080b4ce`
*   라이선스: MIT (아래 전문, 원본 `LICENSE.md`)
*   저작권: Copyright (c) 2022 Lailloken
*   가져온 값: `modules/client log.ahk`의 맵 이벤트 판정 규칙과 은신처 맵 등급 표, `data/english/mercenaries.json`의 용병 첫 인사 문구(`crates/core/src/map_events.rs`), `modules/screen-checks.ahk`의 화면 검사 영역 비율(`crates/core/src/detect.rs`)

### MIT License

```text
MIT License

Copyright (c) 2022 Lailloken

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```


## Rust 크레이트 의존성

전체 Rust 크레이트 의존성 고지는 릴리스 패키징 시 다음 명령으로 생성합니다.
`cargo about generate --workspace --locked -o target/about.md about.hbs`
생성한 고지는 배포 ZIP의 `THIRD_PARTY_NOTICES.md`에 포함합니다.
