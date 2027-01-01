//! Screenshot toolbar order editor.
use super::*;
use winrust_common::topbar_toolbar::{self as toolbar, Item};

const FILE: &str = "topbar-snip-buttons.txt";
const BASE: u8 = 90;
pub(super) fn handles(id: u8) -> bool { (BASE..BASE + 14).contains(&id) }

fn current() -> Vec<Item> {
    toolbar::parse(&appdata_dir().and_then(|d| std::fs::read_to_string(d.join(FILE)).ok()).unwrap_or_default())
}

fn state<const ID: u8>() -> String {
    let on = current().get((ID - BASE) as usize).is_some_and(|p| p.visible);
    if on { t!("Показано", "Shown").into() } else { t!("Скрыто", "Hidden").into() }
}

fn row<const ID: u8>(item: Item) -> Row {
    Row::Cycle(toolbar::label(item.key).into(), state::<ID>, Op::BarOpt(ID))
}

pub(super) fn choices(id: u8) -> (Vec<String>, Option<usize>) {
    let visible = current().get((id - BASE) as usize).is_some_and(|p| p.visible);
    (vec![t!("Выше", "Move up").into(), t!("Ниже", "Move down").into(), if visible { t!("Скрыть", "Hide").into() } else { t!("Показать", "Show").into() }], None)
}

pub(super) fn choose(id: u8, op: usize) {
    let mut items = current();
    if toolbar::change(&mut items, (id - BASE) as usize, op) {
        if let Some(d) = appdata_dir() { let _ = winrust_common::user_fs::write(d.join(FILE), toolbar::encode(&items)); }
        reload_topbar(0);
    }
}

pub(super) fn reset() {
    if let Some(d) = appdata_dir() { let _ = winrust_common::user_fs::remove_file(d.join(FILE)); }
    reload_topbar(0);
}

pub(super) fn rows() -> Vec<Row> {
    let mut v = Vec::new();
    let mut prev = None;
    for (i, item) in current().into_iter().enumerate() {
        if prev != Some(item.tool) {
            v.push(Row::Header((if item.tool { t!("Панель снимка: разметка", "Screenshot toolbar: annotation tools", ar: "شريط أدوات لقطة الشاشة: أدوات التعليق التوضيحي", zh: "截图工具栏 · 标注工具", tw: "擷取工具列 · 標註工具", ja: "スクリーンショットツールバー：注釈ツール", pt: "Barra de captura: anotações", cs: "Panel snímku: anotace", es: "Barra de captura: anotaciones", de: "Screenshot-Leiste: Anmerkungen", fr: "Barre de capture : annotations", tr: "Ekran görüntüsü araç çubuğu: işaretleme", ko: "스크린샷 도구 모음 · 주석", uk: "Панель знімка: розмітка", pl: "Pasek narzędzi zrzutów: narzędzia adnotacji") } else { t!("Панель снимка: действия", "Screenshot toolbar: actions", ar: "شريط أدوات لقطة الشاشة: الإجراءات", zh: "截图工具栏 · 操作", tw: "擷取工具列 · 動作", ja: "スクリーンショットツールバー：操作", pt: "Barra de captura: ações", cs: "Panel snímku: akce", es: "Barra de captura: acciones", de: "Screenshot-Leiste: Aktionen", fr: "Barre de capture : actions", tr: "Ekran görüntüsü araç çubuğu: işlemler", ko: "스크린샷 도구 모음 · 작업", uk: "Панель знімка: дії", pl: "Pasek narzędzi zrzutów: akcje") }).into()));
            prev = Some(item.tool);
        }
        v.push(match i {
            0 => row::<90>(item),
            1 => row::<91>(item),
            2 => row::<92>(item),
            3 => row::<93>(item),
            4 => row::<94>(item),
            5 => row::<95>(item),
            6 => row::<96>(item),
            7 => row::<97>(item),
            8 => row::<98>(item),
            9 => row::<99>(item),
            10 => row::<100>(item),
            11 => row::<101>(item),
            12 => row::<102>(item),
            13 => row::<103>(item),
            _ => continue,
        });
    }
    v.push(Row::Item(t!("Сбросить панель снимка", "Reset screenshot toolbar", ar: "إعادة تعيين شريط أدوات لقطة الشاشة", zh: "恢复截图工具栏默认顺序和显隐", tw: "還原擷取工具列預設順序與顯示狀態", ja: "スクリーンショットツールバーをリセット", pt: "Redefinir barra de captura", cs: "Obnovit výchozí panel snímku", es: "Restablecer barra de captura", de: "Screenshot-Leiste zurücksetzen", fr: "Réinitialiser la barre de capture", tr: "Ekran görüntüsü araç çubuğunu sıfırla", ko: "스크린샷 도구 모음 초기화", uk: "Скинути панель знімка", pl: "Zresetuj pasek narzędzi zrzutów").into(), String::new(), Cmd::BarAction(52)));
    v
}
