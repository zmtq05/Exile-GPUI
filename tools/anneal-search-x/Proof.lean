module
prelude
public import Expected
import Anneal.MirWp
import Anneal.MirSymExec
import Init.Omega
namespace Proof
open Trusted.MirAst Trusted.MirSemantics Anneal.MirWp Anneal.MirSymExec Anneal.MirTotal

def raw : SymScalar := .var 0 .i64 true
def cap : SymScalar := .var 1 .i64 true
def inputs : List SymVal := [.scalar raw, .scalar cap]
def low : SymBool := .cmp .lt raw (.lit ⟨.i64, true, 0⟩)
def high : SymBool := .cmp .gt raw cap

-- 실제 MIR의 세 경로와 반환값을 기호로 실행한다. 28은 입력 수가 아니라 실행 단계 한도다.
theorem paths :
    symRunPaths Captured.body_0 28 (.lit true) (symEntry Captured.body_0 inputs) =
      some [(.bin .bitAnd (.not low) high, .scalar cap),
            (.bin .bitAnd (.not low) (.not high), .scalar raw),
            (low, .conc (Spec.arg 0))] := rfl

def env (a b : BitVec 128) : SymEnv
  | 0 => Spec.arg a
  | _ => Spec.arg b

theorem evaluated (a b : BitVec 128)
    (ha : truncateBits .i64 a = a) (hb : truncateBits .i64 b = b) :
    let e := env a b
    low.eval e = decide (Spec.value a < 0) ∧
    high.eval e = decide (Spec.value b < Spec.value a) ∧
    (SymVal.scalar raw).eval e = Spec.arg a ∧ (SymVal.scalar cap).eval e = Spec.arg b := by
  dsimp only [low, high, raw, cap, SymVal.eval, SymBool.eval, SymScalar.eval, env, Spec.arg]
  simp only [evalBinOpComp_eq, truncateBitsComp_eq, ha, hb]
  exact ⟨rfl, rfl, True.intro, True.intro⟩

theorem and_eval (e : SymEnv) (l r : SymBool) :
    (SymBool.bin .bitAnd l r).eval e = (l.eval e && r.eval e) := by
  dsimp only [SymBool.eval]
  rw [evalBinOpComp_eq]
  rfl

-- 가능한 모든 인수에 대해 실제로 선택된 반환값이 수학적 clip과 같은지 확인한다.
theorem run (a b : BitVec 128)
    (ha : truncateBits .i64 a = a) (hb : truncateBits .i64 b = b) :
    ∃ result : BitVec 128, Spec.value result = Spec.clip (Spec.value a) (Spec.value b) ∧
      Executes Captured.body_0 (mkState 0 0 (initLocalsLoop Captured.body_0
        [Spec.arg a, Spec.arg b] 0 Captured.body_0.locals)) (Spec.arg result) := by
  have ⟨hl, hh, hr, hc⟩ := evaluated a b ha hb
  have args : inputs.map (SymVal.eval (env a b)) = [Spec.arg a, Spec.arg b] := by
    simp only [inputs, List.map, hr, hc]
  have ⟨res, mem, cond, exec⟩ := symRunPaths_sound rfl paths (env a b) rfl
  rw [symEntry_toState, args] at exec
  cases mem with
  | head _ =>
    change (SymBool.bin .bitAnd (.not low) high).eval (env a b) = true at cond
    rw [and_eval, Bool.and_eq_true] at cond
    have ⟨hn, hp⟩ := cond
    change (!low.eval (env a b)) = true at hn
    rw [Bool.not_eq_true', hl] at hn
    rw [hh] at hp
    refine ⟨b, ?_, ?_⟩
    · rw [Spec.clip, ite_eq_right (of_decide_eq_false hn), ite_eq_left (of_decide_eq_true hp)]
    · have e := exec
      dsimp only at e
      rw [hc] at e
      exact e
  | tail _ rest =>
    cases rest with
    | head _ =>
      change (SymBool.bin .bitAnd (.not low) (.not high)).eval (env a b) = true at cond
      rw [and_eval] at cond
      change ((!low.eval (env a b)) && (!high.eval (env a b))) = true at cond
      rw [Bool.and_eq_true, Bool.not_eq_true', Bool.not_eq_true', hl, hh] at cond
      refine ⟨a, ?_, ?_⟩
      · rw [Spec.clip, ite_eq_right (of_decide_eq_false cond.1), ite_eq_right (of_decide_eq_false cond.2)]
      · have e := exec
        dsimp only at e
        rw [hr] at e
        exact e
    | tail _ rest =>
      cases rest with
      | head _ =>
        change low.eval (env a b) = true at cond
        rw [hl] at cond
        refine ⟨0, ?_, exec⟩
        rw [Spec.clip, ite_eq_left (of_decide_eq_true cond)]
        rfl
      | tail _ empty => cases empty

-- 유효한 부호 있는 i64 입력마다 실행이 끝나고, 명세와 다른 결과는 나오지 않는다.
theorem endpoint : Spec.endpoint Captured.program := by
  intro a b ha hb
  have ⟨result, eq, execution⟩ := run a b ha hb
  have ⟨fuel, steps⟩ := executes_iff_wpState.mp execution
  have valid : ValidEntryArgs Captured.body_0 [Spec.arg a, Spec.arg b] := by
    change checkArgsMatch [Spec.arg a, Spec.arg b] [.int .i64 true, .int .i64 true] = true
    exact checkArgsMatch_cons_iff.mpr
      ⟨_, _, rfl, checkVal_int_iff.mpr ⟨a, rfl, ha⟩,
       checkArgsMatch_cons_iff.mpr ⟨_, _, rfl, checkVal_int_iff.mpr ⟨b, rfl, hb⟩, rfl⟩⟩
  have found : Trusted.MirSemantics.getElem? Captured.program.bodies 0 =
      some Captured.body_0 := rfl
  have ex : execProg (entryProgForBody Captured.program 0) fuel
      { args := [Spec.arg a, Spec.arg b] }
      (fun o => o = .returned ⟨Spec.arg result, ⟨[]⟩⟩) := by
    unfold execProg
    rw [initState_entryProgForBody found rfl valid]
    exact execOutcomeState_entryProg_of_noFault found (isSingleFrame0_mkState 0 0 _) steps rfl
  have ⟨safe, reached, terminates, post⟩ := spec_and_behavior_of_wp_eq (wpProg_of_execProg ex)
  exact ⟨result, eq, safe, reached, terminates, post _ rfl⟩

-- 두 끝을 따로 자른 반열림 구간이 화면과 정확히 교차하며 축소 변환도 안전하다.
theorem axis : Spec.bounds := by
  intro x width client hx₀ hx₁ hw₀ hw₁ hc₀ hc₁
  dsimp only [Spec.clip]
  split <;> split <;> try split
  all_goals (repeat' constructor) <;> first | omega | (intro p; constructor <;> omega)

public theorem verify : Expected.claim := by
  refine ⟨rfl, rfl, rfl, rfl, rfl, rfl, ?_, endpoint, axis⟩
  intro i body found
  cases i with
  | zero =>
    have h : Captured.body_0 = body := Option.some.inj found
    subst body
    refine ⟨found, rfl, ?_⟩
    intro args valid _
    change checkArgsMatch args [.int .i64 true, .int .i64 true] = true at valid
    have ⟨v, rest, hv, va, vr⟩ := checkArgsMatch_cons_iff.mp valid
    have ⟨w, tail, hw, vb, vt⟩ := checkArgsMatch_cons_iff.mp vr
    have ⟨a, eqA, ha⟩ := checkVal_int_iff.mp va
    have ⟨b, eqB, hb⟩ := checkVal_int_iff.mp vb
    rw [hv, hw, checkArgsMatch_nil_iff.mp vt, eqA, eqB]
    exact (endpoint a b ha hb).elim fun _ r => r.2.1
  | succ i => cases found

end Proof
