module
prelude
public import Trusted.MirSemantics

@[expose] public section
namespace Spec
open Trusted.MirAst Trusted.MirSemantics

def clip (raw limit : Int) : Int :=
  if raw < 0 then 0 else if limit < raw then limit else raw

-- Rust의 i64 인수는 MIR 모델의 128비트 슬롯에서 유효한 하위 64비트를 쓴다.
def arg (b : BitVec 128) : Val := .scalar ⟨.i64, true, b⟩
noncomputable def value (b : BitVec 128) : Int := decodeScalar ⟨.i64, true, b⟩

noncomputable def endpoint (p : Program) : Prop :=
  ∀ a b : BitVec 128, truncateBits .i64 a = a → truncateBits .i64 b = b →
    let prog := entryProgForBody p 0
    let call : Query := { args := [arg a, arg b] }
    ∃ result : BitVec 128,
      let out : TerminalOut := .returned ⟨arg result, ⟨[]⟩⟩
      value result = clip (value a) (value b) ∧
        WellFormed prog call ∧ Behavior prog call out ∧ (¬ Diverges prog call) ∧
        SatisfiesPost prog call (fun observed => observed = out)

-- 두 호출의 수학적 합성이다. 빈 구간과 화면을 완전히 벗어난 입력도 포함한다.
def bounds : Prop :=
  ∀ x width client : Int, -2147483648 ≤ x → x ≤ 2147483647 →
    0 ≤ width → width ≤ 4294967295 → 0 ≤ client → client ≤ 4294967295 →
    let start := x - 8
    let stop := x + width + 8
    let left := clip start client
    let right := clip stop client
    (-9223372036854775808) ≤ start ∧ stop ≤ 9223372036854775807 ∧
      0 ≤ left ∧ left ≤ right ∧ right ≤ client ∧
      left ≤ 2147483647 ∧ 0 ≤ right - left ∧ right - left ≤ 4294967295 ∧
      (∀ p : Int, (left ≤ p ∧ p < right) ↔ (0 ≤ p ∧ p < client ∧ start ≤ p ∧ p < stop))

noncomputable def specs : Specs := ⟨fun _ _ => True, fun p => endpoint p ∧ bounds⟩
end Spec
end
