; Kaldırma penceresindeki "Uygulama verilerini sil" kutusu Tauri'de yalnız WebView2'nin klasörünü
; (dev.pathfinder.app) siler. İşaretliyse Pathfinder'ın kendi verileri de gider: ayarlar, kullanım
; sayıları, geçici dosya defterleri ve indirilen bileşenler. Yalnız adı bilinenler silinir; klasör
; başka bir şey yüzünden boş değilse kalır.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    Delete "$LOCALAPPDATA\pathfinder\settings.json"
    Delete "$LOCALAPPDATA\pathfinder\usage.json"
    RMDir /r "$LOCALAPPDATA\pathfinder\gecici"
    RMDir /r "$LOCALAPPDATA\pathfinder\components"
    RMDir "$LOCALAPPDATA\pathfinder"
  ${EndIf}
!macroend
