# search_region 가로축 경계 실험

앱에는 의존성을 추가하지 않는다. [실제 함수](../../crates/core/src/detect.rs)의
가로축 계산만 대상으로 하며, 세로축·창 캡처·게임 동작은 검증 범위 밖이다.

- [lib.rs](lib.rs)는 한쪽 끝을 자르는 독립 함수다. Anneal이 추출하는 Rust 코드는
  이 함수 하나다. [명세](Spec.lean)와 [증명](Proof.lean)은 캡처한 MIR에서 두
  부호 있는 64비트 인수의 세 분기를 검사한다. 유효한 입력마다 안전하게 종료하고
  `Spec.clip`과 같은 값을 내는지 확인한다.
- `Spec.bounds`는 별도의 정수 명제다. 모든 `i32` 원점 `x`, `u32` 너비 `w`와 창 너비
  `W`에 대해 `[x - 8, x + w + 8)`의 두 끝을 `[0, W]`에 맞춰 자르면
  `0 ≤ left ≤ right ≤ W`이고 결과가 원래 구간과 화면의 교집합과 정확히 같다.
  빈 구간도 포함하며 중간 계산과 `i32` 원점·`u32` 결과 너비의 범위도 확인한다.
- [parity.rs](parity.rs)는 두 끝을 조합해 실제 `exile_core::detect::search_region`과
  경계 2,640건·고정 시드 50,000건을 비교한다. 별도로 `i64::clamp`와 40회 대조한다.
  표본 대조는 앱 함수 전체의 형식 증명이 아니다.

## Rust 대조 검사

저장소 루트에서 실행한다. 임시 패키지만 만들고 기존 워크스페이스와 잠금 파일은 변경하지 않는다.

```bash
work=$(mktemp -d)
cp Cargo.lock "$work/"
cat > "$work/Cargo.toml" <<EOF
[package]
name = "search-x-check"
version = "0.0.0"
edition = "2024"
publish = false

[dev-dependencies]
exile-core = { path = "$PWD/crates/core" }

[[test]]
name = "parity"
path = "$PWD/tools/anneal-search-x/parity.rs"

[workspace]
EOF
cargo test --manifest-path "$work/Cargo.toml" --test parity
```

## Anneal 검증

[고정 버전 안내](https://github.com/google/anneal/blob/f0489d845663878455604fc70e83fcebf484de7a/docs/alpha.md)를
따른다. x86-64 Linux와 기본 격리 기능이 필요하다. 저장소 루트에서 실행한다.

```bash
(
  set -e
  work=$(mktemp -d)
  export XDG_CACHE_HOME="$work/cache" PATH="$work/bin:$PATH"
  cargo install --locked --root "$work" cargo-anneal@0.2.0-alpha.18
  cargo anneal setup
  cargo anneal verify --request tools/anneal-search-x/request.json \
    --artifacts "$work/artifacts" --receipt-out "$work/receipt.json"
)
```

종료 코드 0과 영수증의 `selected_unit_verified`를 함께 확인한다.
격리 단계에서 중단되면 MIR 추출이나 별도 Lean 타입 검사 성공을 Anneal 통과로 보지 않는다.
