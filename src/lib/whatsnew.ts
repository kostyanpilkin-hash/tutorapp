// Тексты окна «Что нового» — по версиям, на трёх языках.
// Показывается один раз при первом запуске новой версии
// (пометка whatsnew_seen в настройках) и по кнопке в «О программе».

export interface WhatsNewEntry {
  version: string;
  items: { ru: string[]; en: string[]; be: string[] };
}

export const WHATS_NEW: WhatsNewEntry[] = [
  {
    version: "0.3.5",
    items: {
      ru: [
        "Бот больше не сходит с ума в чате ученика: команды вроде /today и /week теперь честно показывают расписание, а на непонятный текст бот вежливо отвечает «понимаю только кнопки меню» — вместо восьми одинаковых «Кабинет ученика привязан».",
        "Напоминание «Занятие через сутки» больше не прилетает за 16 минут до начала: если занятие создано уже внутри окна напоминания, протухшее молчит — срабатывает ближайший честный.",
        "Окно «Что нового» больше не ругается при закрытии и не вылезает на каждом запуске — пометка «уже видели» теперь сохраняется.",
      ],
      en: [
        "The bot no longer goes crazy in the student chat: commands like /today and /week now honestly show the schedule, and unknown text gets a polite «I only understand the menu buttons» — instead of eight identical «Student cabinet linked».",
        "The «Lesson in 24 hours» reminder no longer arrives 16 minutes before the start: if a lesson is created inside the reminder window, the stale one stays silent — the nearest honest one fires.",
        "The «What's new» window no longer complains when closed and does not pop up on every launch — the «already seen» mark is now saved.",
      ],
      be: [
        "Бот больш не вар'яціць у чаце вучня: каманды накшталт /today і /week цяпер сумленна паказваюць расклад, а на незразумелы тэкст бот ветліва адказвае «разумею толькі кнопкі меню» — замест васьмі аднолькавых «Кабінет вучня прывязаны».",
        "Нагадванне «Занятак праз суткі» больш не прылятае за 16 хвілін да пачатку: калі занятак створаны ўжо ўнутры акна нагадвання, сапсаванае маўчыць — спрацоўвае бліжэйшы сумленны.",
        "Акно «Што новага» больш не лаецца пры закрыцці і не выскоквае пры кожным запуску — адзнака «ужо бачылі» цяпер захоўваецца.",
      ],
    },
  },
  {
    version: "0.3.4",
    items: {
      ru: [
        "Окно «Что нового» больше не ругается при закрытии и не вылезает на каждом запуске — пометка «уже видели» теперь сохраняется.",
      ],
      en: [
        "The «What's new» window no longer complains when closed and does not pop up on every launch — the «already seen» mark is now saved.",
      ],
      be: [
        "Акно «Што новага» больш не лаецца пры закрыцці і не выскоквае пры кожным запуску — адзнака «ужо бачылі» цяпер захоўваецца.",
      ],
    },
  },
  {
    version: "0.3.3",
    items: {
      ru: [
        "Починена выдача приглашений из карточки ученика: приложение не понимало формат срока жизни кода от облака. Кнопки «Пригласить ученика/родителя» теперь выдают ссылку.",
      ],
      en: [
        "Fixed invitation issuing from the student card: the app did not understand the cloud's code-expiry format. «Invite student/parent» buttons now produce a link.",
      ],
      be: [
        "Выправлена выдача запрашэнняў з карткі вучня: прыкладанне не разумела фармат тэрміну жыцця кода ад воблака. Кнопкі «Запрасіць вучня/бацьку» цяпер выдаюць спасылку.",
      ],
    },
  },
  {
    version: "0.3.2",
    items: {
      ru: [
        "Исправлена выдача приглашений: блок «Бот» в карточке ученика не показывался, а «Напомнить об оплате» отвечала ошибкой — приложение неверно собирало адрес облака. Теперь приглашения, статусы и напоминания работают.",
      ],
      en: [
        "Fixed invitation issuing: the «Bot» block in the student card did not show up and «Remind about payment» failed with an error — the app built the cloud address incorrectly. Invites, statuses and reminders now work.",
      ],
      be: [
        "Выправлена выдача запрашэнняў: блок «Бот» у картцы вучня не паказваўся, а «Нагадаць пра аплату» адказвала памылкай — прыкладанне няправільна збірала адрас воблака. Цяпер запрашэнні, статусы і нагадванні працуюць.",
      ],
    },
  },
  {
    version: "0.3.1",
    items: {
      ru: [
        "Учеников и родителей теперь можно приглашать в бота прямо из карточки ученика: кнопка «Пригласить» выдаёт ссылку в Telegram, а ученик выбирает язык и получает своё меню — расписание, домашка с отметкой «Выполнил» и отзывы.",
        "У родителя своё меню: расписание, домашка, отзывы и «Оплаты» — текущий долг или остаток предоплаченных занятий.",
        "Напоминания о занятиях приходят и семье: у ученика и родителя свои чипы «за 24 ч / 2 ч / 1 ч / 15 мин» с полным отключением.",
        "Бот сам сообщает семье об отменах и переносах: одиночные правки — отдельными сообщениями, переезд серии — одним подробным, пачки мелочей склеиваются в «N изменений».",
        "Напоминание об оплате теперь улетает родителю напрямую, а вам приходит копия. В карточке ученика — выключатели уведомлений и оплат для каждой роли.",
        "У отзыва появились четыре аудитории (только мне / ученику / родителю / всем) и восемь настроений вместо четырёх.",
      ],
      en: [
        "Students and parents can now be invited to the bot right from the student card: the «Invite» button gives a Telegram link, and the student picks a language and gets their own menu — schedule, homework with a «Done» mark and reviews.",
        "The parent gets their own menu: schedule, homework, reviews and «Payments» — current debt or the prepaid lessons balance.",
        "Lesson reminders reach the family too: student and parent have their own «24h / 2h / 1h / 15min» chips with a full-off option.",
        "The bot now tells the family about cancellations and reschedules itself: single edits come as separate messages, a series move as one detailed note, batches of small edits collapse into «N changes».",
        "The payment reminder now flies straight to the parent while you get a copy. The student card has notification and payment switches for each role.",
        "Reviews now have four audiences (only me / student / parent / everyone) and eight moods instead of four.",
      ],
      be: [
        "Вучняў і бацькоў цяпер можна запрашаць у бота прама з карткі вучня: кнопка «Запрасіць» выдае спасылку ў Telegram, а вучань выбірае мову і атрымлівае сваё меню — расклад, хатняя заданне з адзнакай «Выканаў» і водгукі.",
        "У бацькі сваё меню: расклад, хатняя заданне, водгукі і «Аплаты» — бягучы доўг або астатак аплачаных заняткаў.",
        "Нагадванні пра заняткі прыходзяць і сям'і: у вучня і бацькі свае чыпы «за 24 г / 2 г / 1 г / 15 хв» з поўным адключэннем.",
        "Бот сам паведамляе сям'і пра адмены і пераносы: адзіночныя правкі — асобнымі паведамленнямі, пераезд серыі — адным падрабязным, пачкі дробязі склейваюцца ў «N змяненняў».",
        "Нагадванне пра аплату цяпер ляціць бацьку наўпрост, а вам прыходзіць копія. У картцы вучня — выключальнікі апавяшчэнняў і аплат для кожнай ролі.",
        "У водгуку з'явіліся чатыры аўдыторыі (толькі мне / вучню / бацьку / усім) і восем настрояў замест чатырох.",
      ],
    },
  },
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
