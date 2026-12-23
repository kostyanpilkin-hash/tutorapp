import { describe, expect, it } from "vitest";
import { buildParticipantInputs, sameLessonInput, templateParticipants, type ParticipantDraft } from "./lessonMutation";
import { lessonToInput, type LessonInput } from "@/types/lesson";
import type { Lesson, LessonStudent } from "@/types/lesson";

function member(studentId: string, cost: number | null, currency: string | null, paymentStatus: string): LessonStudent {
  return { studentId, name: studentId, cost, currency, paymentStatus, color: null, timezone: null, lessonNote: "", paidViaPrepaid: false };
}

function lesson(students: LessonStudent[], extra: Partial<Lesson> = {}): Lesson {
  return {
    id: "l1",
    studentName: "",
    subject: "Math",
    startAt: "2026-11-23T14:00:00.000Z",
    durationMinutes: 60,
    cost: null,
    currency: null,
    link: null,
    materialsLink: null,
    recurrenceRule: null,
    recurrenceParentId: null,
    recurrenceInstanceDate: null,
    color: null,
    notes: "",
    materials: "",
    status: "completed",
    paymentStatus: "unpaid",
    students,
    reminders: [],
    createdAt: "",
    updatedAt: "",
    startedAt: null,
    ...extra,
  };
}

// Draft exactly as LessonFormDialog initializes it from `original`.
function draftFrom(original: Lesson): ParticipantDraft {
  const studentCosts: ParticipantDraft["studentCosts"] = {};
  for (const s of original.students) {
    if (s.cost != null) studentCosts[s.studentId] = { cost: String(s.cost), currency: s.currency || "USD" };
  }
  return {
    selectedIds: original.students.map((s) => s.studentId),
    customGroupCosts: original.students.length > 1 && Object.keys(studentCosts).length > 0,
    studentCosts,
    cost: original.cost?.toString() || "",
    currency: original.currency || "USD",
    paymentStatus: (original.paymentStatus || "unpaid") as ParticipantDraft["paymentStatus"],
  };
}

describe("buildParticipantInputs", () => {
  const group = lesson([member("A", 100, "USD", "paid"), member("B", 80, "USD", "unpaid")]);

  it("editing_notes_preserves_mixed_participant_payments", () => {
    const out = buildParticipantInputs(draftFrom(group), group);
    expect(out).toEqual([
      { studentId: "A", cost: 100, currency: "USD", paymentStatus: "paid" },
      { studentId: "B", cost: 80, currency: "USD", paymentStatus: "unpaid" },
    ]);
  });

  it("explicit_mark_all_paid_updates_both", () => {
    const out = buildParticipantInputs({ ...draftFrom(group), paymentStatus: "paid" }, group);
    expect(out.map((s) => s.paymentStatus)).toEqual(["paid", "paid"]);
  });

  it("adding_participant_does_not_reset_existing", () => {
    const draft = draftFrom(group);
    const out = buildParticipantInputs({ ...draft, selectedIds: [...draft.selectedIds, "C"] }, group);
    expect(out[0].paymentStatus).toBe("paid");
    expect(out[1].paymentStatus).toBe("unpaid");
    expect(out[2]).toEqual({ studentId: "C", cost: null, currency: null, paymentStatus: null });
  });

  it("empty_school_cost_remains_null", () => {
    const school = lesson([member("S", null, null, "unpaid")], { cost: null, currency: null, status: "scheduled" });
    const out = buildParticipantInputs(draftFrom(school), school);
    expect(out).toEqual([{ studentId: "S", cost: null, currency: null, paymentStatus: "unpaid" }]);
  });

  it("single_student_individual_cost_survives_unrelated_edit", () => {
    // ls.cost can diverge from lessons.cost after a bulk student-cost update.
    const single = lesson([member("A", 120, "EUR", "paid")], { cost: 100, currency: "USD", paymentStatus: "paid" });
    const out = buildParticipantInputs(draftFrom(single), single);
    expect(out).toEqual([{ studentId: "A", cost: 120, currency: "EUR", paymentStatus: "paid" }]);
  });

  it("changing_lesson_cost_applies_to_non_custom_participants", () => {
    const single = lesson([member("A", 100, "USD", "unpaid")], { cost: 100, currency: "USD" });
    const out = buildParticipantInputs({ ...draftFrom(single), cost: "150" }, single);
    expect(out).toEqual([{ studentId: "A", cost: null, currency: null, paymentStatus: "unpaid" }]);
  });

  it("series_template_does_not_inherit_one_occurrence_payment", () => {
    const out = templateParticipants(buildParticipantInputs(draftFrom(group), group));
    expect(out.map((s) => s.paymentStatus)).toEqual([null, null]);
    expect(out.map((s) => s.cost)).toEqual([100, 80]);
  });

  it("new_lesson_uses_lesson_defaults", () => {
    const draft: ParticipantDraft = {
      selectedIds: ["A", "B"],
      customGroupCosts: false,
      studentCosts: {},
      cost: "50",
      currency: "USD",
      paymentStatus: "unpaid",
    };
    expect(buildParticipantInputs(draft, null)).toEqual([
      { studentId: "A", cost: null, currency: null, paymentStatus: null },
      { studentId: "B", cost: null, currency: null, paymentStatus: null },
    ]);
  });
});
describe("sameLessonInput", () => {
  const base = lesson([member("A", 100, "USD", "unpaid"), member("B", 80, "USD", "paid")], {
    notes: "hello",
    reminders: [{ id: "r1", lessonId: "l1", minutesBefore: 60 }],
  });
  const input = (): LessonInput => lessonToInput(base);

  it("identical_inputs_are_equal", () => {
    expect(sameLessonInput(input(), input())).toBe(true);
  });

  it("student_and_reminder_order_does_not_matter", () => {
    const a = input();
    const b = input();
    b.students = [...b.students].reverse();
    b.reminders = [30, 60];
    a.reminders = [60, 30];
    expect(sameLessonInput(a, b)).toBe(true);
  });

  it("notes_change_is_detected", () => {
    const b = input();
    b.notes = "changed";
    expect(sameLessonInput(input(), b)).toBe(false);
  });

  it("status_change_is_detected", () => {
    const b = input();
    b.status = "cancelled";
    expect(sameLessonInput(input(), b)).toBe(false);
  });

  it("cost_change_is_detected", () => {
    const b = input();
    b.cost = 999;
    expect(sameLessonInput(input(), b)).toBe(false);
  });

  it("participant_payment_change_is_detected", () => {
    const b = input();
    b.students = b.students.map((s) => (s.studentId === "A" ? { ...s, paymentStatus: "paid" } : s));
    expect(sameLessonInput(input(), b)).toBe(false);
  });

  it("removed_participant_is_detected", () => {
    const b = input();
    b.students = b.students.filter((s) => s.studentId !== "B");
    expect(sameLessonInput(input(), b)).toBe(false);
  });

  it("same_instant_in_different_iso_form_is_equal", () => {
    const b = input();
    b.startAt = new Date(base.startAt).toISOString();
    expect(sameLessonInput(input(), b)).toBe(true);
  });

  it("null_cost_ignores_currency_diff", () => {
    const free = lesson([member("A", null, null, "unpaid")], { cost: null, currency: null });
    const a = lessonToInput(free);
    const b = lessonToInput(free);
    b.currency = "EUR";
    expect(sameLessonInput(a, b)).toBe(true);
  });
});
