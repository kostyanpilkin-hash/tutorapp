import { invoke } from "@tauri-apps/api/core";
import type { Lesson, LessonInput, OverlapInfo, FinanceReport } from "@/types/lesson";
import type { Student, StudentFinance, StudentInput, StudentSettingsLog, DebtEntry, ActivityLogEntry } from "@/types/student";
import type { FamilyBotCfg, FiredReminderEntry, TgStatus, TgConnectResult, Homework, HomeworkInput, LessonReview, ReviewInput, PaymentTemplate, PaymentTemplateInput } from "@/types/generated";
import { useToastStore } from "@/stores/toastStore";
import { queryClient } from "@/lib/queryClient";
import { keys } from "@/lib/queryKeys";

export type { FiredReminderEntry };

function errMessage(e: unknown): string {
  if (typeof e === "string") return e;
  if (e && typeof e === "object" && "message" in e) {
    const msg = String((e as { message: unknown }).message);
    // If it's a validation error from Rust, it will be in format "Ошибка валидации: {...}"
    if (msg.includes("Ошибка валидации")) {
      return msg;
    }
    return msg;
  }
  return "Неизвестная ошибка";
}

export function overlapNamesFromError(e: unknown): string | null {
  const msg = errMessage(e);
  return msg.startsWith("OVERLAP:") ? msg.slice("OVERLAP:".length) : null;
}

async function call<T>(fn: () => Promise<T>, opts?: { silent?: boolean }): Promise<T> {
  try {
    return await fn();
  } catch (e) {
    if (!opts?.silent && overlapNamesFromError(e) === null) {
      useToastStore.getState().error(errMessage(e));
    }
    throw e;
  }
}

export interface SyncStatus {
  enabled: boolean;
  host_url: string | null;
  last_sync_at: string | null;
  last_sync_error: string | null;
  unseen_overwrites: number;
  device_id: string;
}

export interface SyncReport {
  pushed: number;
  pulled: number;
  has_more: boolean;
}

export interface TgChatEntry {
  chat_id: number;
  role: string;
  student_id: string | null;
  lang: string;
}

export interface TgChatCode {
  code: string;
  expires_at: number;
}

export interface OverwriteEntry {
  id: string;
  table_name: string;
  row_id: string;
  loser_json: string;
  winner_json: string;
  created_at: string;
  seen: boolean;
}

export const api = {
  getLessons: (from: string, to: string) =>
    call(() => invoke<Lesson[]>("get_lessons", { from, to })),

  getExpandedLessons: (from: string, to: string) =>
    call(() => invoke<Lesson[]>("get_expanded_lessons", { from, to })),

  getLesson: (id: string) => call(() => invoke<Lesson>("get_lesson", { id })),
  startLesson: (lessonId: string, instanceDate?: string) =>
    call(() => invoke<void>("start_lesson", { lessonId, instanceDate })),

  createLesson: (input: LessonInput) =>
    call(() => invoke<Lesson>("create_lesson", { input })),

  updateLesson: (id: string, input: LessonInput) =>
    call(() => invoke<Lesson>("update_lesson", { id, input })),

  /** "This and following": one backend transaction; returns the new series. */
  splitLessonSeries: (parentId: string, instanceDate: string, input: LessonInput, ruleOverride: string | null) =>
    call(() => invoke<Lesson>("split_lesson_series", { parentId, instanceDate, input, ruleOverride })),

  deleteLesson: (id: string) => call(() => invoke<void>("delete_lesson", { id })),

  deleteLessonSeries: (id: string) => call(() => invoke<void>("delete_lesson_series", { id })),

  deleteLessonSeriesFromInstance: (id: string, instanceDate: string) =>
    call(() => invoke<string>("delete_lesson_series_from_instance", { id, instanceDate })),

  restoreLessonArchive: (archiveId: string) =>
    call(() => invoke<void>("restore_lesson_archive", { archiveId })),

  updateLessonStatus: (id: string, status: string, paymentStatus?: string) =>
    call(() =>
      invoke<Lesson>("update_lesson_status", {
        id,
        status,
        paymentStatus: paymentStatus ?? null,
      }),
    ),

  checkOverlaps: (startAt: string, durationMinutes: number, excludeId?: string) =>
    call(() =>
      invoke<OverlapInfo[]>("check_overlaps", {
        startAt,
        durationMinutes,
        excludeId: excludeId ?? null,
      }),
    ),

  getTodayLessons: () => call(() => invoke<Lesson[]>("get_today_lessons")),

  getFiredReminders: (limit?: number) =>
    call(() => invoke<FiredReminderEntry[]>("get_fired_reminders", { limit: limit ?? null })),

  getSettings: () => call(() => invoke<Record<string, string>>("get_settings")),

  setSetting: async (key: string, value: string) => {
    await call(() => invoke<void>("set_setting", { key, value }));
    await queryClient.invalidateQueries({ queryKey: keys.settings() });
  },

  syncStatus: () => call(() => invoke<SyncStatus>("sync_status")),
  setSyncHost: (url: string) => call(() => invoke<void>("set_sync_host", { url })),
  disableSync: () => call(() => invoke<void>("disable_sync")),
  syncNow: () => call(() => invoke<SyncReport>("sync_now")),
  listOverwrites: () => call(() => invoke<OverwriteEntry[]>("list_overwrites")),
  restoreOverwrite: (id: string) => call(() => invoke<void>("restore_overwrite", { id })),
  markOverwritesSeen: () => call(() => invoke<void>("mark_overwrites_seen")),

  snoozeReminder: (
    lessonId: string,
    instanceStart: string,
    minutesBefore: number,
    snoozeMinutes: number,
  ) =>
    call(() =>
      invoke<void>("snooze_reminder", {
        lessonId,
        instanceStart,
        minutesBefore,
        snoozeMinutes,
      }),
    ),

  appInfo: () => call(() => invoke<{ version: string; platform: string }>("app_info")),

  getDbPath: () => call(() => invoke<string>("get_db_path")),

  backupDatabase: () => call(() => invoke<string | null>("backup_database")),

  createDesktopShortcut: () => call(() => invoke<void>("create_desktop_shortcut")),

  getFinanceReport: (period: string, anchor: string, customFrom?: string, customTo?: string) =>
    call(() =>
      invoke<FinanceReport>("get_finance_report", {
        period,
        anchor,
        customFrom: customFrom ?? null,
        customTo: customTo ?? null,
      }),
    ),

  getStudents: (includeArchived = false) =>
    call(() => invoke<Student[]>("get_students", { includeArchived })),

  getStudent: (id: string) => call(() => invoke<Student>("get_student", { id })),

  createStudent: (input: StudentInput) =>
    call(() => invoke<Student>("create_student", { input })),

  updateStudent: (id: string, input: StudentInput) =>
    call(() => invoke<Student>("update_student", { id, input })),

  archiveStudent: (id: string, archived: boolean) =>
    call(() => invoke<Student>("archive_student", { id, archived })),

  pickStudentPhoto: (studentId: string) =>
    call(() => invoke<string | null>("pick_student_photo", { studentId })),

  removeStudentPhoto: (studentId: string) =>
    call(() => invoke<Student>("remove_student_photo", { studentId })),

  getStudentLessons: (studentId: string) =>
    call(() => invoke<Lesson[]>("get_student_lessons", { studentId })),

  getStudentFinance: (studentId: string) =>
    call(() => invoke<StudentFinance>("get_student_finance", { studentId })),

  applyPrepaidLessons: (studentId: string) =>
    call(() => invoke<void>("apply_prepaid_lessons", { studentId })),

  updateStudentLessonsCurrency: (studentId: string, currency: string, cost: number) =>
    call(() => invoke<void>("update_student_lessons_currency", { studentId, currency, cost })),

  countStudentLessonsForLinkUpdate: (studentId: string, link: string | null) =>
    call(() => invoke<number>("count_student_lessons_for_link_update", { studentId, link })),

  updateStudentLessonsLink: (studentId: string, link: string | null) =>
    call(() => invoke<number>("update_student_lessons_link", { studentId, link })),

  getStudentSettingsLog: (studentId?: string) =>
    call(() => invoke<StudentSettingsLog[]>("get_student_settings_log", { studentId })),

  getActivityLog: (category?: string, limit?: number, offset?: number) =>
    call(() => invoke<ActivityLogEntry[]>("get_activity_log", { category, limit, offset })),

  getPhoneLink: () => call(() => invoke<string | null>("get_phone_link")),
  getPhoneLinks: () => call(() => invoke<string[]>("get_phone_links")),

  tgStatus: () => call(() => invoke<TgStatus>("tg_status")),
  tgConnect: (token: string) =>
    call(() => invoke<TgConnectResult>("tg_connect", { token })),
  tgDisconnect: () => call(() => invoke<void>("tg_disconnect")),
  tgPreferences: () =>
    call(() =>
      invoke<{ offsets: number[]; fields: string[]; digest_time: string; evening_time: string; quiet_from: string; quiet_to: string; bot_mode: string }>(
        "tg_preferences",
      ),
    ),
  tgBotMode: (cloud: boolean) => call(() => invoke<void>("tg_bot_mode", { cloud })),
  tgTest: () => call(() => invoke<void>("tg_test")),
  tgChats: () => call(() => invoke<TgChatEntry[]>("tg_chats")),
  tgChatCode: (role: string, studentId?: string | null) =>
    call(() => invoke<TgChatCode>("tg_chat_code", { role, studentId: studentId ?? null })),
  tgChatRevoke: (chatId: number) => call(() => invoke<void>("tg_chat_revoke", { chatId })),
  familyBotGet: (studentId: string) =>
    call(() => invoke<FamilyBotCfg>("family_bot_get_cmd", { studentId })),
  familyBotSet: (studentId: string, cfg: FamilyBotCfg) =>
    call(() => invoke<void>("family_bot_set_cmd", { studentId, cfg })),
  resetPhoneKey: () => call(() => invoke<void>("reset_phone_key")),
  setPhoneServer: (enabled: boolean) =>
    call(() => invoke<void>("set_phone_server", { enabled })),

  getDebtLessons: () =>
    call(() => invoke<DebtEntry[]>("get_debt_lessons")),

  markDebtPaid: (lessonId: string, studentId: string) =>
    call(() => invoke<void>("mark_debt_paid", { lessonId, studentId })),

  setDebtArchived: (lessonId: string, studentId: string, archived: boolean) =>
    call(() => invoke<void>("set_debt_archived", { lessonId, studentId, archived })),


  homeworkList: (studentId: string) =>
    call(() => invoke<Homework[]>("homework_list", { studentId })),

  homeworkCreate: (input: HomeworkInput) =>
    call(() => invoke<Homework>("homework_create", { input })),

  homeworkUpdate: (id: string, text: string, dueAt: string | null) =>
    call(() => invoke<void>("homework_update", { id, text, dueAt })),

  homeworkDelete: (id: string) =>
    call(() => invoke<void>("homework_delete", { id })),

  homeworkCheck: (id: string, result: string, decision: string, dueAt: string | null) =>
    call(() => invoke<Homework>("homework_check", { id, result, decision, dueAt })),

  homeworkDueSuggestion: (studentId: string) =>
    call(() => invoke<string>("homework_due_suggestion_cmd", { studentId }), { silent: true }),

  reviewUpsert: (input: ReviewInput) =>
    call(() => invoke<LessonReview>("review_upsert", { input })),

  reviewDelete: (id: string) =>
    call(() => invoke<void>("review_delete", { id })),

  reviewSetVisibility: (id: string, visible: boolean) =>
    call(() => invoke<void>("review_set_visibility", { id, visible })),

  reviewList: (studentId: string) =>
    call(() => invoke<LessonReview[]>("review_list", { studentId })),

  reviewForLesson: (lessonId: string, lessonDate: string) =>
    call(() => invoke<LessonReview[]>("review_for_lesson", { lessonId, lessonDate })),

  paymentTemplateList: () =>
    call(() => invoke<PaymentTemplate[]>("payment_template_list")),

  paymentTemplateUpsert: (input: PaymentTemplateInput) =>
    call(() => invoke<PaymentTemplate>("payment_template_upsert", { input })),

  paymentTemplateDelete: (id: string) =>
    call(() => invoke<void>("payment_template_delete", { id })),

  paymentTemplateSetDefault: (id: string) =>
    call(() => invoke<void>("payment_template_set_default", { id })),

  sendPaymentReminder: (studentId: string, templateId?: string) =>
    call(() => invoke<void>("send_payment_reminder", { studentId, templateId: templateId ?? null })),

  reviewPhrasesGet: () =>
    call(() => invoke<string[]>("review_phrases_get")),

  reviewPhrasesSet: (phrases: string[]) =>
    call(() => invoke<void>("review_phrases_set", { phrases })),

  getStudentPhotoDataUrl: (path: string) =>
    call(() => invoke<string>("get_student_photo_data_url", { path }), { silent: true }),
};
