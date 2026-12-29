//! Bot texts. `lang` is the app language (ru/en/be).

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum L { Ru, En, Be }

pub fn lang(code: &str) -> L {
    match code {
        "en" => L::En,
        "be" => L::Be,
        _ => L::Ru,
    }
}

/// Slavic plural rule (ru/be): 1 → one, 2–4 → few, else many.
fn slav(n: i64, one: &'static str, few: &'static str, many: &'static str) -> &'static str {
    let n = n.rem_euclid(100);
    if (11..=14).contains(&n) {
        return many;
    }
    match n % 10 {
        1 => one,
        2..=4 => few,
        _ => many,
    }
}

pub struct T(pub L);
impl T {
    fn s(&self, ru: &'static str, en: &'static str, be: &'static str) -> &'static str {
        match self.0 { L::Ru => ru, L::En => en, L::Be => be }
    }
    pub fn welcome(&self) -> &'static str { self.s("Привет! Это бот TutorApp. Введите код из настроек приложения, чтобы привязать бот.", "Hi! This is the TutorApp bot. Enter the code from the app settings to link.", "Прывітанне! Гэта бот TutorApp. Увядзіце код з налад праграмы, каб прывязаць бот.") }
    // ---------- семейный контур (ученик/родитель) ----------
    pub fn fam_student_welcome(&self) -> &'static str { self.s("Приглашение принято! Твоё меню 👇", "Invite accepted! Your menu 👇", "Запрашэнне прынята! Тваё меню 👇") }
    pub fn fam_parent_welcome(&self) -> &'static str { self.s("Приглашение принято! Ваше меню 👇", "Invite accepted! Your menu 👇", "Запрашэнне прынята! Вашае меню 👇") }
    pub fn fam_lang_ok(&self) -> &'static str { self.s("Язык: русский", "Language: English", "Мова: беларуская") }
    /// «по вторникам и четвергам» — список BYDAY-кодов в разговорной форме.
    pub fn fam_days_phrase(&self, codes: &[String]) -> String {
        let name = |c: &str| -> String {
            let d: &'static str = match (self.0, c) {
                (L::Ru, "MO") => "понедельникам", (L::Ru, "TU") => "вторникам",
                (L::Ru, "WE") => "средам", (L::Ru, "TH") => "четвергам",
                (L::Ru, "FR") => "пятницам", (L::Ru, "SA") => "субботам",
                (L::Ru, "SU") => "воскресеньям",
                (L::Be, "MO") => "панядзелках", (L::Be, "TU") => "аўторках",
                (L::Be, "WE") => "серадах", (L::Be, "TH") => "чацвяргах",
                (L::Be, "FR") => "пятніцах", (L::Be, "SA") => "суботах",
                (L::Be, "SU") => "нядзелях",
                (L::En, "MO") => "Mondays", (L::En, "TU") => "Tuesdays",
                (L::En, "WE") => "Wednesdays", (L::En, "TH") => "Thursdays",
                (L::En, "FR") => "Fridays", (L::En, "SA") => "Saturdays",
                (L::En, "SU") => "Sundays",
                _ => "",
            };
            if d.is_empty() { c.to_string() } else { d.to_string() }
        };
        let mut names: Vec<String> = codes.iter().map(|c| name(c)).collect();
        let last = names.pop().unwrap_or_default();
        let and = match self.0 { L::Ru => "и", L::Be => "і", L::En => "and" };
        let list = if names.is_empty() {
            last
        } else {
            format!("{} {and} {}", names.join(", "), last)
        };
        match self.0 {
            L::Ru => format!("по {list}"),
            L::Be => format!("па {list}"),
            L::En => format!("on {list}"),
        }
    }
    pub fn watch_cancel(&self, date: &str, time: &str) -> String {
        match self.0 {
            L::Ru => format!("❌ Занятие {date} в {time} отменено"),
            L::En => format!("❌ Lesson on {date} at {time} cancelled"),
            L::Be => format!("❌ Занятак {date} у {time} адменены"),
        }
    }
    pub fn watch_move(&self, from: &str, to: &str) -> String {
        match self.0 {
            L::Ru => format!("🔁 Занятие перенесено: было {from} → стало {to}"),
            L::En => format!("🔁 Lesson moved: was {from} → now {to}"),
            L::Be => format!("🔁 Занятак перанесены: было {from} → стала {to}"),
        }
    }
    pub fn watch_create(&self, date: &str, time: &str) -> String {
        match self.0 {
            L::Ru => format!("➕ Новое занятие: {date} в {time}"),
            L::En => format!("➕ New lesson: {date} at {time}"),
            L::Be => format!("➕ Новы занятак: {date} у {time}"),
        }
    }
    pub fn watch_series_move(&self, from: &str, to: &str, since: &str) -> String {
        match self.0 {
            L::Ru => format!("🔁 Расписание изменилось: занятия {from} переезжают {to}, начиная с {since}"),
            L::En => format!("🔁 Schedule changed: lessons {from} move {to}, starting {since}"),
            L::Be => format!("🔁 Расклад змяніўся: заняткі {from} пераязджаюць {to}, пачынаючы з {since}"),
        }
    }
    pub fn watch_series_create(&self, desc: &str, first: &str) -> String {
        match self.0 {
            L::Ru => format!("📅 Добавлены занятия: {desc}, первое — {first}"),
            L::En => format!("📅 Lessons added: {desc}, first — {first}"),
            L::Be => format!("📅 Дададзены заняткі: {desc}, першы — {first}"),
        }
    }
    pub fn watch_series_removed(&self, desc: &str, last: &str) -> String {
        match self.0 {
            L::Ru => format!("🗑 Занятия {desc} убраны из расписания, последнее — {last}"),
            L::En => format!("🗑 Lessons {desc} removed from schedule, last — {last}"),
            L::Be => format!("🗑 Заняткі {desc} прыбраны з раскладу, апошні — {last}"),
        }
    }
    pub fn watch_glued(&self, n: i64) -> String {
        match self.0 {
            L::Ru => format!("📋 Расписание обновлено: {n} {} — смотрите «Расписание»", slav(n, "изменение", "изменения", "изменений")),
            L::En => format!("📋 Schedule updated: {n} {} — see «Schedule»", if n == 1 { "change" } else { "changes" }),
            L::Be => format!("📋 Расклад абноўлены: {n} {} — глядзіце «Расклад»", slav(n, "змяненне", "змяненні", "змяненняў")),
        }
    }
    pub fn fam_pay_title(&self) -> &'static str { self.s("💳 Оплаты", "💳 Payments", "💳 Аплаты") }
    pub fn fam_pay_clean(&self) -> &'static str { self.s("Всё оплачено ✅", "All paid ✅", "Усё аплачана ✅") }
    /// «К оплате: 120 USD за 4 занятия» — сумма уже отформатирована.
    pub fn fam_pay_debt(&self, sums: &str, n: i64) -> String {
        match self.0 {
            L::Ru => format!("К оплате: {sums} за {n} {}", slav(n, "занятие", "занятия", "занятий")),
            L::En => format!("Due: {sums} for {n} {}", if n == 1 { "lesson" } else { "lessons" }),
            L::Be => format!("Да аплаты: {sums} за {n} {}", slav(n, "занятак", "заняткі", "заняткаў")),
        }
    }
    /// Остаток предоплаты: «Оплачено вперёд — осталось 3 занятия».
    pub fn fam_pay_prepaid(&self, n: i64) -> String {
        match self.0 {
            L::Ru => format!("Оплачено вперёд — осталось {n} {}", slav(n, "занятие", "занятия", "занятий")),
            L::En => format!("Prepaid — {n} {} left", if n == 1 { "lesson" } else { "lessons" }),
            L::Be => format!("Аплачана наперад — засталося {n} {}", slav(n, "занятак", "заняткі", "заняткаў")),
        }
    }
    pub fn fam_reviews_title(&self) -> &'static str { self.s("⭐ Отзывы о занятиях", "⭐ Lesson reviews", "⭐ Водгукі пра заняткі") }
    pub fn fam_reviews_empty(&self) -> &'static str { self.s("Отзывов пока нет", "No reviews yet", "Водгукаў пакуль няма") }
    /// Настроение занятия — те же эмодзи и подписи, что в приложении.
    pub fn fam_mood(&self, mood: &str) -> &'static str {
        match mood {
            "fire" => self.s("🔥 горел", "🔥 on fire", "🔥 гарэў"),
            "great" => self.s("😄 отлично", "😄 great", "😄 выдатна"),
            "good" => self.s("🙂 хорошо", "🙂 good", "🙂 добра"),
            "ok" => self.s("😐 нормально", "😐 okay", "😐 нармальна"),
            "tired" => self.s("😴 уставший", "😴 tired", "😴 стомлены"),
            "hard" => self.s("😓 тяжело", "😓 hard", "😓 цяжка"),
            "down" => self.s("😤 не в духе", "😤 down", "😤 не ў настроі"),
            "storm" => self.s("🌧️ совсем никак", "🌧️ really rough", "🌧️ зусім ніяк"),
            _ => "",
        }
    }
    pub fn fam_hw_title(&self) -> &'static str { self.s("📚 Домашка", "📚 Homework", "📚 Хатка") }
    pub fn fam_hw_empty(&self) -> &'static str { self.s("Домашки нет — отдыхай 🎉", "No homework — enjoy 🎉", "Хаткі няма — адпачывай 🎉") }
    pub fn fam_hw_due(&self, date: &str) -> String { match self.0 { L::Ru => format!("срок: {date}"), L::En => format!("due: {date}"), L::Be => format!("тэрмін: {date}") } }
    pub fn fam_hw_done_btn(&self) -> &'static str { self.s("✅ Выполнил", "✅ Done", "✅ Зроблена") }
    pub fn fam_hw_marked(&self) -> &'static str { self.s("✓ выполнено — жди проверки", "✓ done — awaiting check", "✓ зроблена — чакай праверкі") }
    pub fn fam_hw_checked(&self) -> &'static str { self.s("проверено:", "checked:", "праверана:") }
    pub fn fam_hw_result(&self, result: &str) -> &'static str {
        match result {
            "done" => self.s("принято ✅", "accepted ✅", "прынята ✅"),
            "partial" => self.s("частично ◐", "partial ◐", "часткова ◐"),
            "with_errors" => self.s("с ошибками ⚠️", "with errors ⚠️", "з памылкамі ⚠️"),
            "not_done" => self.s("не сделано ❌", "not done ❌", "не зроблена ❌"),
            _ => "",
        }
    }
    pub fn fam_hw_already(&self) -> &'static str { self.s("Уже отмечено 👍", "Already marked 👍", "Ужо адзначана 👍") }
    pub fn fam_hw_done_notify(&self, name: &str, text: &str) -> String {
        match self.0 {
            L::Ru => format!("{name} отметил(а) домашку выполненной: {text}"),
            L::En => format!("{name} marked homework as done: {text}"),
            L::Be => format!("{name} адзначыў(ла) хатку зробленай: {text}"),
        }
    }
    pub fn fam_schedule_title(&self) -> &'static str { self.s("📅 Ближайшие занятия", "📅 Upcoming lessons", "📅 Найбліжэйшыя заняткі") }
    pub fn fam_no_lessons(&self) -> &'static str { self.s("Пока занятий нет 🎉", "No lessons yet 🎉", "Пакуль заняткаў няма 🎉") }
    pub fn fam_soon(&self) -> &'static str { self.s("Эта кнопка скоро заработает 🙂", "This button is coming soon 🙂", "Гэтая кнопка хутка запрацуе 🙂") }
    pub fn fam_min(&self, n: i64) -> String { match self.0 { L::Ru => format!("{n} мин"), L::En => format!("{n} min"), L::Be => format!("{n} хв") } }
    pub fn m_schedule(&self) -> &'static str { self.s("📅 Расписание", "📅 Schedule", "📅 Расклад") }
    pub fn m_homework(&self) -> &'static str { self.s("📚 Домашка", "📚 Homework", "📚 Хатка") }
    pub fn m_reviews(&self) -> &'static str { self.s("⭐ Отзывы", "⭐ Reviews", "⭐ Водгукі") }
    pub fn m_payments(&self) -> &'static str { self.s("💳 Оплаты", "💳 Payments", "💳 Аплаты") }
    pub fn code_ok(&self) -> &'static str { self.s("Бот привязан ✅", "Bot linked ✅", "Бот прывязаны ✅") }
    pub fn code_bad(&self) -> &'static str { self.s("Неверный или устаревший код.", "Invalid or expired code.", "Няслушны або састарэлы код.") }
    pub fn no_access(&self) -> &'static str { self.s("Бот не привязан. Откройте Настройки → Telegram-бот в приложении.", "Bot is not linked. Open Settings → Telegram bot in the app.", "Бот не прывязаны. Адкрыйце Налады → Telegram-бот у праграме.") }
    pub fn today(&self) -> &'static str { self.s("Сегодня", "Today", "Сёння") }
    pub fn tomorrow(&self) -> &'static str { self.s("Завтра", "Tomorrow", "Заўтра") }
    pub fn week(&self) -> &'static str { self.s("Неделя", "Week", "Тыдзень") }
    pub fn morning_digest(&self) -> &'static str { self.s("🌅 Утренняя сводка", "🌅 Morning digest", "🌅 Ранішняя зводка") }
    pub fn evening_digest(&self) -> &'static str { self.s("🌙 Вечерний итог", "🌙 Evening digest", "🌙 Вячэрні вынік") }
    pub fn debts(&self) -> &'static str { self.s("💸 Должники", "💸 Debts", "💸 Пазальнікі") }
    pub fn settings(&self) -> &'static str { self.s("⚙️ Настройки", "⚙️ Settings", "⚙️ Налады") }
    pub fn free_day(&self) -> &'static str { self.s("Сегодня свободно — можно выдохнуть 🌿", "No lessons today — breathe easy 🌿", "Сёння вольна — можна выдыхнуць 🌿") }
    pub fn no_lessons(&self) -> &'static str { self.s("Занятий нет — день твой.", "No lessons — the day is yours.", "Заняткаў няма — дзень твой.") }
    pub fn no_debts(&self) -> &'static str { self.s("Должников нет — порядок ✅", "No debts — all square ✅", "Пазальнікаў няма — парадак ✅") }
    pub fn done(&self) -> &'static str { self.s("✅ Проведено", "✅ Done", "✅ Праведзена") }
    pub fn no_show(&self) -> &'static str { self.s("❌ Не состоялось", "❌ No-show", "❌ Не адбылося") }
    pub fn paid(&self) -> &'static str { self.s("💰 Оплачено", "💰 Paid", "💰 Аплачана") }
    pub fn cancel(&self) -> &'static str { self.s("🚫 Отменить", "🚫 Cancel", "🚫 Адмяніць") }
    pub fn confirm_cancel(&self) -> &'static str { self.s("Отменить занятие?", "Cancel this lesson?", "Адмяніць занятак?") }
    pub fn yes(&self) -> &'static str { self.s("Да, отменить", "Yes, cancel", "Так, адмяніць") }
    pub fn back(&self) -> &'static str { self.s("« Назад", "« Back", "« Назад") }
    pub fn done_marked(&self) -> &'static str { self.s("Отмечено как проведённое ✅", "Marked as completed ✅", "Адзначана як праведзенае ✅") }
    pub fn no_show_marked(&self) -> &'static str { self.s("Отмечено: не состоялось ❌", "Marked as no-show ❌", "Адзначана: не адбылося ❌") }
    pub fn paid_marked(&self) -> &'static str { self.s("Оплата отмечена 💰", "Marked as paid 💰", "Аплата адзначана 💰") }
    pub fn cancelled_marked(&self) -> &'static str { self.s("Занятие отменено 🚫", "Lesson cancelled 🚫", "Занятак адменены 🚫") }
    /// "Занятие через 1 час" / "Lesson in 30 minutes" / "Занятак праз 2 гадзіны".
    pub fn reminder_title(&self, h: i64, m: i64) -> String {
        match self.0 {
            L::Ru => {
                let span = if h >= 24 {
                    "сутки".to_string()
                } else if h > 0 && m > 0 {
                    format!("{h} ч {m} мин")
                } else if h > 0 {
                    format!("{h} {}", slav(h, "час", "часа", "часов"))
                } else {
                    format!("{m} {}", slav(m, "минуту", "минуты", "минут"))
                };
                format!("Занятие через {span}")
            }
            L::En => {
                let span = if h >= 24 {
                    "24 hours".to_string()
                } else if h > 0 && m > 0 {
                    format!("{h}h {m}m")
                } else if h > 0 {
                    format!("{h} hour{}", if h == 1 { "" } else { "s" })
                } else {
                    format!("{m} minute{}", if m == 1 { "" } else { "s" })
                };
                format!("Lesson in {span}")
            }
            L::Be => {
                let span = if h >= 24 {
                    "суткі".to_string()
                } else if h > 0 && m > 0 {
                    format!("{h} г {m} хв")
                } else if h > 0 {
                    format!("{h} {}", slav(h, "гадзіну", "гадзіны", "гадзін"))
                } else {
                    format!("{m} {}", slav(m, "хвіліну", "хвіліны", "хвілін"))
                };
                format!("Занятак праз {span}")
            }
        }
    }
    pub fn cancelled_done(&self) -> &'static str { self.s("🚫 Отменено", "🚫 Cancelled", "🚫 Адменена") }
    /// "{n} занятий" / "{n} lessons" / "{n} заняткаў" with proper plurals.
    pub fn lessons_count(&self, n: i64) -> String {
        match self.0 {
            L::Ru => format!("{n} {}", slav(n, "занятие", "занятия", "занятий")),
            L::En => format!("{n} lesson{}", if n == 1 { "" } else { "s" }),
            L::Be => format!("{n} {}", slav(n, "занятак", "заняткі", "заняткаў")),
        }
    }
    pub fn total_label(&self) -> &'static str { self.s("Итого", "Total", "Разам") }
    pub fn grand_total(&self) -> &'static str { self.s("Всего", "Grand total", "Усяго") }
    pub fn field_student(&self) -> &'static str { self.s("Ученик", "Student", "Вучань") }
    pub fn field_time(&self) -> &'static str { self.s("Время", "Time", "Час") }
    pub fn field_link(&self) -> &'static str { self.s("Ссылка", "Link", "Спасылка") }
    pub fn field_subject(&self) -> &'static str { self.s("Предмет", "Subject", "Прадмет") }
    pub fn field_duration(&self) -> &'static str { self.s("Длительность", "Duration", "Працягласць") }
    pub fn field_notes(&self) -> &'static str { self.s("Заметки", "Notes", "Нататкі") }
    pub fn field_payment(&self) -> &'static str { self.s("Оплата", "Payment", "Аплата") }
    pub fn field_cost(&self) -> &'static str { self.s("Цена", "Cost", "Кошт") }
    pub fn notify_offsets(&self) -> &'static str { self.s("Напоминания за:", "Remind before:", "Нагадванні за:") }
    pub fn msg_fields(&self) -> &'static str { self.s("Поля сообщения:", "Message fields:", "Палі паведамлення:") }
    pub fn settings_hint(&self) -> &'static str { self.s("Коснитесь пункта, чтобы переключить.", "Tap an item to toggle it.", "Націсніце на пункт, каб пераключыць.") }
    /// Localized reminder-offset caption: "15 мин" / "1 h" / "1 дзень".
    pub fn offset_label(&self, m: i64) -> String {
        match m {
            1440 => match self.0 {
                L::Ru => "1 день".to_string(),
                L::En => "1 day".to_string(),
                L::Be => "1 дзень".to_string(),
            },
            m if m >= 60 => match self.0 {
                L::Ru => format!("{} ч", m / 60),
                L::En => format!("{} h", m / 60),
                L::Be => format!("{} г", m / 60),
            },
            _ => match self.0 {
                L::Ru => format!("{m} мин"),
                L::En => format!("{m} min"),
                L::Be => format!("{m} хв"),
            },
        }
    }
    pub fn unpaid_label(&self) -> &'static str { self.s("Не оплачено:", "Unpaid:", "Не аплачана:") }
    pub fn link_text(&self) -> &'static str { self.s("Ссылка", "Link", "Спасылка") }
    pub fn test_ok(&self) -> &'static str { self.s("Связь с TutorApp работает ✅", "TutorApp connection works ✅", "Сувязь з TutorApp працуе ✅") }
    pub fn keyboard_on(&self) -> &'static str { self.s("Кнопки меню — под полем ввода ⌨️", "Menu buttons live under the input field ⌨️", "Кнопкі меню — пад полем уводу ⌨️") }
    pub fn hw_assign(&self) -> &'static str { self.s("📋 Домашка", "📋 Homework", "📋 Хатняе") }
    pub fn hw_ask_text(&self) -> &'static str { self.s("Пришлите текст задания одним сообщением.", "Send the assignment text as one message.", "Дашліце тэкст задання адным паведамленнем.") }
    pub fn hw_ask_due(&self) -> &'static str { self.s("К какому сроку? Выберите кнопкой или введите дату (25.12).", "Due when? Pick a button or type a date (25.12).", "Да якога тэрміну? Абярыце кнопкай або увядзіце дату (25.12).") }
    pub fn hw_due_none(&self) -> &'static str { self.s("Без срока", "No due date", "Без тэрміну") }
    pub fn hw_too_long(&self) -> &'static str { self.s("Слишком длинно — задание до 2000 символов. Пришлите короче.", "Too long — assignments are limited to 2000 characters. Send a shorter one.", "Занадта доўга — заданне да 2000 сімвалаў. Дашліце карацей.") }
    pub fn hw_bad_date(&self) -> &'static str { self.s("Не понял дату. Введите как 25.12 или выберите кнопку.", "Could not parse the date. Type it as 25.12 or pick a button.", "Не зразумеў дату. Увядзіце як 25.12 або абярыце кнопку.") }
    pub fn hw_done(&self) -> &'static str { self.s("Домашнее задание задано ✅", "Homework assigned ✅", "Хатняе заданне зададзена ✅") }
    pub fn hw_cancelled(&self) -> &'static str { self.s("Выдача домашки отменена.", "Homework assignment cancelled.", "Выдача хатняга адменена.") }
    pub fn hw_ask_after_done(&self) -> &'static str { self.s("Задать домашку?", "Assign homework?", "Задаць хатняе?") }
    pub fn hw_ask_assign(&self) -> &'static str { self.s("Задать домашнее задание?", "Assign homework?", "Задаць хатняе заданне?") }
    pub fn hw_digest_line(&self, n: i64) -> String { match self.0 { L::Ru => format!("📋 домашек к проверке сегодня: {n}"), L::En => format!("📋 homework to check today: {n}"), L::Be => format!("📋 хатніх да праверкі сёння: {n}") } }
    pub fn hw_no(&self) -> &'static str { self.s("Нет", "No", "Не") }
    pub fn add_what(&self) -> &'static str { self.s("Что добавить?", "What to add?", "Што дадаць?") }
    pub fn rv_button(&self) -> &'static str { self.s("📝 Отзыв", "📝 Review", "📝 Водгук") }
    pub fn nothing_btn(&self) -> &'static str { self.s("Ничего", "Nothing", "Нічога") }
    pub fn rv_pick_student(&self) -> &'static str { self.s("Кому отзыв?", "Review for whom?", "Каму водгук?") }
    pub fn rv_ask_text(&self) -> &'static str { self.s("Пришлите текст отзыва одним сообщением.", "Send the review text as one message.", "Дашліце тэкст водгуку адным паведамленнем.") }
    pub fn rv_too_long(&self) -> &'static str { self.s("Слишком длинно — отзыв до 2000 символов. Пришлите короче.", "Too long — reviews are limited to 2000 characters. Send a shorter one.", "Занадта доўга — водгук да 2000 сімвалаў. Дашліце карацей.") }
    pub fn rv_done(&self) -> &'static str { self.s("Отзыв сохранён ✅", "Review saved ✅", "Водгук захаваны ✅") }
    pub fn rv_cancelled(&self) -> &'static str { self.s("Отзыв отменён.", "Review cancelled.", "Водгук адменены.") }

    pub fn hw_due_next(&self, date: &str) -> String { match self.0 { L::Ru => format!("След. занятие — {date}"), L::En => format!("Next lesson — {date}"), L::Be => format!("Наступны занятак — {date}") } }
    pub fn hw_due_week(&self, date: &str) -> String { match self.0 { L::Ru => format!("+7 дней — {date}"), L::En => format!("+7 days — {date}"), L::Be => format!("+7 дзён — {date}") } }
    pub fn not_linked(&self) -> &'static str { self.s("Неверная команда. Используйте кнопки ниже.", "Unknown command. Use the buttons below.", "Невядомая каманда. Выкарыстоўвайце кнопкі ніжэй.") }
    pub fn paid_label(&self) -> &'static str { self.s("оплачено", "paid", "аплачана") }
    pub fn unpaid_word(&self) -> &'static str { self.s("не оплачено", "unpaid", "не аплачана") }
    pub fn day_free(&self) -> &'static str { self.s("свободно", "free", "вольна") }
    pub fn minutes(&self, n: i64) -> String {
        match self.0 {
            L::Ru => format!("{n} мин"),
            L::En => format!("{n} min"),
            L::Be => format!("{n} хв"),
        }
    }

    pub fn stats_done(&self, n: usize) -> String {
        match self.0 {
            L::Ru => format!("{n} проведено"),
            L::En => format!("{n} done"),
            L::Be => format!("{n} праведзена"),
        }
    }
    pub fn unmarked_line(&self, n: i64) -> String { match self.0 { L::Ru => format!("🕐 Без отметки: {n} — отметьте кнопками ниже"), L::En => format!("🕐 Unmarked: {n} — mark them with the buttons below"), L::Be => format!("🕐 Без адзнакі: {n} — адзначце кнопкамі ніжэй") } }

    pub fn stats(&self) -> &'static str { self.s("📊 Статистика", "📊 Stats", "📊 Статыстыка") }
    pub fn st_done_line(&self, n: i64) -> String { match self.0 { L::Ru => format!("✅ Проведено занятий: {n}"), L::En => format!("✅ Lessons done: {n}"), L::Be => format!("✅ Праведзена заняткаў: {n}") } }
    pub fn st_earned(&self) -> &'static str { self.s("Начислено", "Earned", "Налічана") }
    pub fn st_expected(&self) -> &'static str { self.s("Впереди до конца месяца", "Ahead this month", "Наперадзе да канца месяца") }
    pub fn st_students_line(&self, n: i64) -> String { match self.0 { L::Ru => format!("👤 Учеников занималось: {n}"), L::En => format!("👤 Students taught: {n}"), L::Be => format!("👤 Вучняў займалася: {n}") } }
    pub fn st_debt(&self) -> &'static str { self.s("Живой долг", "Live debt", "Жывы доўг") }
    pub fn st_empty(&self) -> &'static str { self.s("Месяц только разворачивается — цифры появятся после первых занятий.", "The month is just unfolding — numbers will appear after the first lessons.", "Месяц толькі разгортваецца — лічбы з'явяцца пасля першых заняткаў.") }

    pub fn role_student_soon(&self) -> &'static str { self.s("Кабинет ученика привязан ✅ Расписание и домашка появятся здесь скоро.", "Student cabinet linked ✅ Schedule and homework are coming soon.", "Кабінет вучня прывязаны ✅ Расклад і хатнія заданні з'явяцца тут хутка.") }
    pub fn role_parent_soon(&self) -> &'static str { self.s("Кабинет родителя привязан ✅ Уведомления и итоги появятся здесь скоро.", "Parent cabinet linked ✅ Notifications and summaries are coming soon.", "Кабінет бацькі прывязаны ✅ Апавяшчэнні і вынікі з'явяцца тут хутка.") }
    pub fn role_soon(&self) -> &'static str { self.s("Чат привязан ✅ Функции этой роли появятся скоро.", "Chat linked ✅ This role's features are coming soon.", "Чат прывязаны ✅ Функцыі гэтай ролі з'явяцца хутка.") }

    pub fn stats_left(&self, n: usize) -> String {
        match self.0 {
            L::Ru => format!("{n} впереди"),
            L::En => format!("{n} ahead"),
            L::Be => format!("{n} наперадзе"),
        }
    }
}
