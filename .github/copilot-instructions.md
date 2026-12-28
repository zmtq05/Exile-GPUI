# Copilot 코드 리뷰 안내

- 리뷰는 한국어로 쓴다. diff에서 확인한 구체적인 결함만 보고하고 사소한 스타일은 지적하지 않는다.
- GPUI 동작은 루트 `Cargo.toml`의 `gpui`에 고정된 커밋 기준으로 판단한다. 다른 버전의 동작을 가정하지 않는다.
- 오버레이는 게임 전경을 가져오면 안 된다. `App::activate`, `Window::activate_window`, `AttachThreadInput`, 허용 경로 밖의 `SetForegroundWindow`를 결함으로 본다. 허용 경로는 `platform::window::show_settings_window`와 사용자가 설정 창을 닫은 뒤의 `activate_game_after_settings`다.
- `SetWindowPos`·`ShowWindow` 같은 동기 Win32 호출은 App 대여 밖 메인 스레드에서만 가능하다. `render`, `update`, observer, `defer`, `cx.update` 안에서 호출하면 결함이다.
- 그 밖의 규칙은 `AGENTS.md`를 따른다. 실제 게임 로그 원문, 캐릭터명, 계정, 채팅, 시크릿을 인용하지 않는다.
