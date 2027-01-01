//! Screenshot toolbar order shared across settings and Topbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item { pub key: &'static str, pub visible: bool, pub tool: bool }

const BUTTONS: [(&str, bool); 14] = [
    ("pen", true),
    ("box", true),
    ("ellipse", true),
    ("arrow", true),
    ("type", true),
    ("blur", true),
    ("redact", true),
    ("scroll", false),
    ("pin", false),
    ("edit", false),
    ("save", false),
    ("upload", false),
    ("ocr", false),
    ("copy", false),
];

pub fn label(key: &str) -> &'static str {
    match key {
        "pen" => crate::t!("Перо", "Pen", ar: "قلم", tw: "畫筆", zh: "画笔", es: "Lápiz", uk: "Перо", ja: "ペン", pt: "Caneta", cs: "Pero", de: "Stift", fr: "Stylo", tr: "Kalem", ko: "펜", pl: "Pióro"),
        "box" => crate::t!("Рамка", "Box", ar: "مربع", tw: "方框", zh: "矩形框", es: "Rectángulo", uk: "Рамка", ja: "四角形", pt: "Retângulo", cs: "Obdélník", de: "Rechteck", fr: "Rectangle", tr: "Dikdörtgen", ko: "사각형", pl: "Ramka"),
        "ellipse" => crate::t!("Овал", "Ellipse", ar: "بيضاوي", zh: "椭圆", tw: "橢圓", ja: "楕円", pt: "Elipse", cs: "Elipsa", es: "Elipse", de: "Ellipse", fr: "Ellipse", tr: "Elips", ko: "타원", uk: "Овал", pl: "Elipsa"),
        "arrow" => crate::t!("Стрелка", "Arrow", ar: "سهم", tw: "箭頭", zh: "箭头", es: "Flecha", uk: "Стрілка", ja: "矢印", pt: "Seta", cs: "Šipka", de: "Pfeil", fr: "Flèche", tr: "Ok", ko: "화살표", pl: "Strzałka"),
        "type" => crate::t!("Текст", "Text", ar: "النص", ja: "テキスト", pt: "Texto", zh: "文字", cs: "Text", es: "Texto", de: "Text", fr: "Texte", tr: "Metin", tw: "文字", ko: "텍스트", uk: "Текст", pl: "Tekst"),
        "blur" => crate::t!("Размыть", "Blur", ar: "تمويه", tw: "模糊", zh: "模糊", es: "Desenfoque", uk: "Розмити", ja: "ぼかし", pt: "Desfoque", cs: "Rozmazání", de: "Weichzeichnen", fr: "Flou", tr: "Bulanıklaştır", ko: "흐림", pl: "Rozmyj"),
        "redact" => crate::t!("Скрыть", "Redact", ar: "حجب", zh: "防破解马赛克", tw: "隨機遮蔽", ja: "墨消し", pt: "Ocultar", cs: "Začernit", es: "Censurar", de: "Schwärzen", fr: "Masquer", tr: "Maskele", ko: "가리기", uk: "Приховати", pl: "Zakryj"),
        "scroll" => crate::t!("Прокр.", "Scroll", ar: "تمرير", zh: "长截屏", tw: "長截圖", ja: "スクロール", pt: "Rolagem", cs: "Posuv", es: "Desplazar", de: "Scrollen", fr: "Défiler", tr: "Kaydır", ko: "스크롤", pl: "Przewiń"),
        "pin" => crate::t!("Закреп.", "Pin", ar: "تثبيت", tw: "釘選", zh: "贴图", es: "Fijar", uk: "Закріп.", fr: "Épingler", de: "Anheften", tr: "Sabitle", pl: "Przypnij"),
        "edit" => crate::t!("Изм.", "Edit", ar: "تحرير", tw: "編輯", zh: "编辑", es: "Editar", uk: "Змін.", fr: "Modifier", de: "Bearbeiten", tr: "Düzenle", pl: "Edytuj"),
        "save" => crate::t!("Сохр.", "Save", ar: "حفظ", tw: "儲存", zh: "保存", es: "Guardar", uk: "Збер.", fr: "Enregistrer", de: "Speichern", tr: "Kaydet", pl: "Zapisz"),
        "upload" => crate::t!("Загр.", "Upload", ar: "رفع", tw: "上傳", zh: "上传", es: "Subir", uk: "Завантаж.", fr: "Envoyer", de: "Hochladen", tr: "Yükle", pl: "Wyślij"),
        "ocr" => "OCR",
        "copy" => crate::t!("Копир.", "Copy", ar: "نسخ", tw: "複製", zh: "复制", es: "Copia", uk: "Копіюв.", fr: "Copier", de: "Kopieren", tr: "Kopyala", pl: "Kopiuj"),
        _ => "",
    }
}

pub fn parse(text: &str) -> Vec<Item> {
    let mut order = Vec::new();
    for token in text.split_whitespace() {
        let key = match token.trim_start_matches('-') { "text" => "ocr", other => other };
        let Some(&(key, tool)) = BUTTONS.iter().find(|p| p.0 == key) else { continue };
        if !order.iter().any(|p: &Item| p.key == key) { order.push(Item { key, tool, visible: !token.starts_with('-') }); }
    }
    for (key, tool) in BUTTONS {
        if !order.iter().any(|p| p.key == key) { order.push(Item { key, tool, visible: true }); }
    }
    order.sort_by_key(|p| !p.tool);
    order
}

pub fn encode(order: &[Item]) -> String {
    order.iter().map(|p| if p.visible { p.key.to_string() } else { format!("-{}", p.key) }).collect::<Vec<_>>().join(" ")
}

pub fn change(order: &mut [Item], index: usize, op: usize) -> bool {
    if index >= order.len() { return false; }
    if op == 2 { order[index].visible = !order[index].visible; return true; }
    let target = match op { 0 => index.saturating_sub(1), 1 => index + 1, _ => return false };
    if target == index || target >= order.len() || order[index].tool != order[target].tool { return false; }
    order.swap(index, target);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn toolbar_order_visibility_and_groups() {
        let mut order = parse("copy -box pen -text");
        assert_eq!(order[0].key, "box");
        assert!(!order[0].visible);
        assert!(change(&mut order, 0, 1));
        assert_eq!(order[0].key, "pen");
        assert!(!change(&mut order, 6, 1));
        assert!(change(&mut order, 1, 2));
        assert_eq!(parse(&encode(&order)), order);
        assert_eq!(parse("").len(), 14);
    }
}
