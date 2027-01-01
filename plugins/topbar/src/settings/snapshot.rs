use super::*;
use std::{io, path::Path};

thread_local! { static SCOPE: Cell<usize> = const { Cell::new(0) }; }

fn label() -> &'static str {
    t!("Резервная копия панели", "Bar backup", ar: "النسخة الاحتياطية للشريط", tw: "工作列備份", zh: "任务栏备份", ja: "バーのバックアップ", ko: "작업 표시줄 백업", de: "Leistensicherung", fr: "Sauvegarde de la barre", es: "Copia de la barra", pt: "Cópia da barra", cs: "Záloha panelu", tr: "Çubuk yedeği", uk: "Резервна копія панелі", pl: "Kopia zapasowa paska")
}

unsafe fn transfer(export: bool) {
    let Some(file) = pick_file(WIN.get(), export, "WinRust (*.wrbar)\0*.wrbar\0", "wrbar", "WinRust.wrbar") else { return };
    let path = Path::new(&file);
    let result = if export {
        i18n::style::bar_snapshot::export(path)
    } else {
        if MessageBoxW(WIN.get(), wide(t!("Сохранить текущие параметры и восстановить выбранные?", "Back up current settings and restore the selection?", ar: "نسخ الإعدادات الحالية احتياطيًا واستعادة التحديد؟", tw: "先備份目前設定，再還原所選項目？", zh: "先备份当前设置，再还原所选项目？", ja: "現在の設定を保存して選択項目を復元しますか？", ko: "현재 설정을 백업하고 선택 항목을 복원할까요?", de: "Aktuelle Einstellungen sichern und Auswahl wiederherstellen?", fr: "Sauvegarder les réglages et restaurer la sélection ?", es: "¿Guardar los ajustes y restaurar la selección?", pt: "Salvar as configurações e restaurar a seleção?", cs: "Zálohovat nastavení a obnovit výběr?", tr: "Ayarlar yedeklenip seçim geri yüklensin mi?", uk: "Зберегти налаштування й відновити вибране?", pl: "Utworzyć kopię bieżących ustawień i przywrócić wybrane?")).as_ptr(), wide(label()).as_ptr(), MB_YESNO | MB_DEFBUTTON2) != IDYES { return; }
        let result = i18n::style::bar_snapshot::restore(path, SCOPE.get());
        relook(true);
        second::invalidate();
        result
    };
    let (msg, icon) = match result {
        Ok(p) => (format!("{}\n{}", t!("Копия сохранена", "Backup saved", ar: "حُفظت النسخة الاحتياطية", tw: "已儲存備份", zh: "已保存备份", ja: "バックアップを保存しました", ko: "백업 저장됨", de: "Sicherung gespeichert", fr: "Sauvegarde créée", es: "Copia guardada", pt: "Cópia salva", cs: "Záloha uložena", tr: "Yedek kaydedildi", uk: "Копію збережено", pl: "Zapisano kopię zapasową"), p.display()), MB_ICONINFORMATION),
        Err(e) if e.kind() == io::ErrorKind::InvalidData => (t!("Повреждённый или неподдерживаемый файл", "Damaged or unsupported backup", ar: "نسخة احتياطية تالفة أو غير مدعومة", tw: "備份檔已損毀或版本不支援", zh: "备份文件已损坏或版本不支持", ja: "破損または未対応のバックアップ", ko: "손상되었거나 지원되지 않는 백업", de: "Sicherung beschädigt oder nicht unterstützt", fr: "Sauvegarde endommagée ou non prise en charge", es: "Copia dañada o incompatible", pt: "Cópia danificada ou incompatível", cs: "Poškozená nebo nepodporovaná záloha", tr: "Bozuk veya desteklenmeyen yedek", uk: "Пошкоджена або непідтримувана копія", pl: "Uszkodzona lub nieobsługiwana kopia zapasowa").into(), MB_ICONERROR),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (t!("Выберите новое имя", "Choose a new filename", ar: "اختيار اسم ملف جديد", tw: "請使用新的檔名", zh: "请使用新文件名", ja: "別のファイル名を指定してください", ko: "새 파일 이름을 선택하세요", de: "Neuen Dateinamen wählen", fr: "Choisissez un nouveau nom", es: "Elige otro nombre", pt: "Escolha outro nome", cs: "Zvolte nový název", tr: "Yeni bir ad seçin", uk: "Виберіть нове ім’я", pl: "Wybierz nową nazwę pliku").into(), MB_ICONERROR),
        Err(e) => (format!("{}\n{e}", t!("Ошибка", "Operation failed", ar: "فشلت العملية", tw: "操作失敗", zh: "操作失败", ja: "操作失敗", ko: "작업 실패", de: "Vorgang fehlgeschlagen", fr: "Échec", es: "Error", pt: "Falha", cs: "Operace selhala", tr: "İşlem başarısız", uk: "Помилка", pl: "Operacja nie powiodła się")), MB_ICONERROR),
    };
    MessageBoxW(WIN.get(), wide(&msg).as_ptr(), wide(label()).as_ptr(), icon);
}

pub(super) fn rows() -> [Row; 5] {
    let all = t!("Все", "All", ar: "الكل", tw: "全部", zh: "全部", ja: "すべて", ko: "전체", de: "Alle", fr: "Tout", es: "Todo", pt: "Tudo", cs: "Vše", tr: "Tümü", uk: "Усе", pl: "Wszystkie");
    let look = t!("Вид", "Appearance", ar: "المظهر", tw: "外觀", zh: "外观", ja: "外観", ko: "모양", de: "Aussehen", fr: "Aspect", es: "Aspecto", pt: "Aparência", cs: "Vzhled", tr: "Görünüm", uk: "Вигляд", pl: "Wygląd");
    let layout = t!("Положение", "Placement", ar: "الموضع", tw: "位置", zh: "位置", ja: "位置", ko: "위치", de: "Position", fr: "Position", es: "Posición", pt: "Posição", cs: "Poloha", tr: "Konum", uk: "Положення", pl: "Położenie");
    [
        head(label()),
        Row::new(t!("Размер панели и значков, непрозрачность · край экрана и автоскрытие", "Bar size, icon size and opacity · Screen edge and auto-hide", ar: "حجم الشريط وحجم الأيقونة والعتامة · حافة الشاشة والإخفاء التلقائي", tw: "外觀包含工作列大小、圖示大小與不透明度。位置包含螢幕邊緣與自動隱藏。", zh: "外观包含任务栏大小、图标大小和不透明度。位置包含屏幕边缘和自动隐藏。", ja: "バーとアイコンのサイズ、不透明度・位置と自動非表示", ko: "표시줄 및 아이콘 크기와 불투명도 · 위치와 자동 숨김", de: "Leisten- und Symbolgröße, Deckkraft · Rand und Ausblenden", fr: "Taille de la barre et des icônes, opacité · Bord et masquage auto", es: "Tamaño de barra e iconos, opacidad · Borde y ocultación automática", pt: "Tamanho da barra e ícones, opacidade · Borda e ocultação automática", cs: "Velikost panelu a ikon, krytí · Okraj a skrývání", tr: "Çubuk ve simge boyutu, opaklık · Kenar ve otomatik gizleme", uk: "Розмір панелі й піктограм, непрозорість · Край і приховування", pl: "Rozmiar paska, rozmiar ikon i krycie · Krawędź ekranu i autoukrywanie"), Kind::Note, |_| {}),
        Row::new(t!("Экспорт в новый файл", "Export to a new file", ar: "التصدير إلى ملف جديد", tw: "匯出至新檔案", zh: "导出到新文件", ja: "新しいファイルに書き出す", ko: "새 파일로 내보내기", de: "In neue Datei exportieren", fr: "Exporter vers un nouveau fichier", es: "Exportar a un archivo nuevo", pt: "Exportar para novo arquivo", cs: "Exportovat do nového souboru", tr: "Yeni dosyaya aktar", uk: "Експорт у новий файл", pl: "Eksportuj do nowego pliku"), Kind::Action, |_| unsafe { transfer(true) }),
        choice(t!("Восстановить", "Restore scope", ar: "نطاق الاستعادة", tw: "還原範圍", zh: "还原范围", ja: "復元対象", ko: "복원 범위", de: "Wiederherstellen", fr: "Sélection", es: "Restaurar", pt: "Restaurar", cs: "Rozsah", tr: "Kapsam", uk: "Обсяг", pl: "Zakres przywracania"), &[(0, all.into()), (1, look.into()), (2, layout.into())], SCOPE.get(), |i| SCOPE.set(i)),
        Row::new(t!("Восстановить из файла", "Restore from file", ar: "الاستعادة من ملف", tw: "從檔案還原", zh: "从文件还原", ja: "ファイルから復元", ko: "파일에서 복원", de: "Aus Datei wiederherstellen", fr: "Restaurer depuis un fichier", es: "Restaurar desde un archivo", pt: "Restaurar de arquivo", cs: "Obnovit ze souboru", tr: "Dosyadan geri yükle", uk: "Відновити з файлу", pl: "Przywróć z pliku"), Kind::Action, |_| unsafe { transfer(false) }),
    ]
}
