// Тексты окна «Что нового» — по версиям, на трёх языках.
// Показывается один раз при первом запуске новой версии
// (пометка whatsnew_seen в настройках) и по кнопке в «О программе».

export interface WhatsNewEntry {
  version: string;
  items: { ru: string[]; en: string[]; be: string[] };
}

export const WHATS_NEW: WhatsNewEntry[] = [
  {
    version: "0.3.0",
    items: {
      ru: [
        "Telegram-бот получил новое лицо: вместо стены кнопок — карточка занятия. Тап по занятию в списке дня открывает карточку с действиями: провести, оплатить, отменить, задать домашку.",
        "Список должников стал кликабельным: у каждого долга есть кнопка оплаты, а по ученику можно открыть его занятия.",
        "Бот переехал в облако и теперь отвечает, даже когда приложение закрыто: расписание, долги, статистика и действия по занятиям доступны из Telegram в любое время.",
        "В Telegram появилось мини-приложение: экраны дня, недели, должников, домашних заданий и статистики — для того, что тесно в чате.",
        "Приложение научилось выдавать ключи доступа: ученик или родитель сможет привязаться к боту по одноразовому коду (Настройки → Интеграции → «Ключи доступа»).",
        "Новый режим «бот в облаке»: локальный бот спит, отвечает сервер; выключатель возвращает управление приложению.",
        "Под полем ввода в чате с ботом появились постоянные кнопки меню: день, неделя, долги, статистика и настройки всегда под рукой.",
      ],
      en: [
        "The Telegram bot got a new face: instead of a wall of buttons there's a lesson card. Tapping a lesson in the day list opens a card with actions: complete, mark paid, cancel, assign homework.",
        "The debt list is now clickable: every debt has a pay button, and each student opens their lessons.",
        "The bot moved to the cloud and now answers even when the app is closed: schedule, debts, statistics and lesson actions are available in Telegram anytime.",
        "A Telegram mini app appeared: day, week, debts, homework and statistics screens — for everything that is too cramped in a chat.",
        "The app can now issue access keys: a student or parent can link to the bot with a one-time code (Settings → Integrations → «Access keys»).",
        "New «bot in the cloud» mode: the local bot sleeps while the server answers; the switch hands control back to the app.",
        "The bot chat now has persistent menu buttons under the input field: day, week, debts, statistics and settings are always at hand.",
      ],
      be: [
        "Telegram-бот атрымаў новы твар: замест сцяны кнопак — картка занятку. Націск на занятак у спісе дня адкрывае картку з дзеяннямі: правесці, аплаціць, адмяніць, задаць хатнюю.",
        "Спіс даўжнікоў стаў клікабельным: у кожнага доўгу ёсць кнопка аплаты, а па вучню можна адкрыць яго заняткі.",
        "Бот пераехаў у воблака і цяпер адказвае, нават калі праграма закрыта: расклад, даўгі, статыстыка і дзеянні па занятках даступныя ў Telegram у любы час.",
        "У Telegram з'явілася міні-праграма: экраны дня, тыдня, даўжнікоў, хатніх заданняў і статыстыкі — для таго, што цесна ў чаце.",
        "Праграма навучылася выдаваць ключы доступу: вучань або бацька зможа прывязацца да бота па аднаразовым кодзе (Налады → Інтэграцыі → «Ключы доступу»).",
        "Новы рэжым «бот у воблаку»: лакальны бот спіць, адказвае сервер; выключальнік вяртае кіраванне праграме.",
        "Пад полем уводу ў чаце з ботам з'явіліся пастаянныя кнопкі меню: дзень, тыдзень, даўгі, статыстыка і налады заўсёды пад рукой.",
      ],
    },
  },
];
