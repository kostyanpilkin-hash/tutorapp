/**
 * Review helpers: the (lesson row, local date) identity of an expanded lesson
 * and the fixed mood scale. Row id is the part before "::" in expanded
 * instance ids (`parent::ISO`), plain id for real rows.
 */
export const MOODS = ["fire", "great", "good", "ok", "tired", "hard", "down", "storm"] as const;
export type Mood = (typeof MOODS)[number];

/** Кто из семьи видит отзыв: private|student|parent|all. */
export const VISIBILITIES = ["private", "student", "parent", "all"] as const;
export type Visibility = (typeof VISIBILITIES)[number];

export function lessonIdentity(lesson: { id: string; startAt: string }): {
  lessonRowId: string;
  lessonDate: string;
} {
  const lessonRowId = lesson.id.split("::")[0];
  const d = new Date(lesson.startAt);
  const lessonDate = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
  return { lessonRowId, lessonDate };
}

/** A review exists only when at least one of mood/phrase/text is filled. */
export function reviewIsEmpty(mood: string | null, phrase: string | null, text: string | null): boolean {
  return !mood && !phrase?.trim() && !text?.trim();
}
