; The setup file for Windows: for the user alone, so it asks for no administrator. package/windows.sh builds it.
Unicode true
SetCompressor /SOLID lzma
ManifestDPIAware true
RequestExecutionLevel user
Name "sözle"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\sozle"
InstallDirRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\sozle" "InstallLocation"
BrandingText " "
Icon "${ICON}"
UninstallIcon "${ICON}"
XPStyle on
; at the end sözle opens
AutoCloseWindow true
ShowInstDetails nevershow
ShowUninstDetails nevershow

!include LogicLib.nsh
!include Sections.nsh
Page components
Page directory
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles
; shortcut: no Turkmen, which NSIS does not know; add it when somebody asks
LoadLanguageFile "${NSISDIR}\Contrib\Language files\English.nlf"
LoadLanguageFile "${NSISDIR}\Contrib\Language files\Russian.nlf"

LangString busy ${LANG_ENGLISH} "sözle is still running. Please close it and try again."
LangString busy ${LANG_RUSSIAN} "sözle ещё работает. Закройте его и попробуйте снова."
LangString data ${LANG_ENGLISH} "Also delete your texts, recordings, settings and languages?"
LangString data ${LANG_RUSSIAN} "Удалить также ваши тексты, записи, настройки и языки?"

LangString desktop ${LANG_ENGLISH} "Shortcut on the desktop"
LangString desktop ${LANG_RUSSIAN} "Ярлык на рабочем столе"
LangString autostart ${LANG_ENGLISH} "Start with Windows"
LangString autostart ${LANG_RUSSIAN} "Запускать вместе с Windows"
ComponentText "$(choose)" " " " "
LangString choose ${LANG_ENGLISH} "sözle: speak instead of typing. You can change all this later."
LangString choose ${LANG_RUSSIAN} "sözle: говорите вместо того, чтобы печатать. Всё это можно изменить позже."

!define RUN "Software\Microsoft\Windows\CurrentVersion\Run"
!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\sozle"

; Asks a running sözle to end and removes its program.
!macro remove with
  ExecWait '"${with}" quit'
  StrCpy $0 0
  ${DoWhile} ${FileExists} "$INSTDIR\sozle.exe"
    Delete "$INSTDIR\sozle.exe"
    ${If} $0 > 50
      MessageBox MB_ICONSTOP "$(busy)" /SD IDOK
      Abort
    ${EndIf}
    IntOp $0 $0 + 1
    Sleep 200
  ${Loop}
!macroend

Section "sözle"
  SectionIn RO
  SetOutPath "$INSTDIR"
  File "/oname=sozle.new" "${EXE}"
  !insertmacro remove "$INSTDIR\sozle.new"
  Rename "$INSTDIR\sozle.new" "$INSTDIR\sozle.exe"
  CreateShortcut "$SMPROGRAMS\sözle.lnk" "$INSTDIR\sozle.exe"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  ; no version: sözle updates itself, and it would soon be wrong
  WriteRegStr HKCU "${UNINSTALL}" "DisplayName" "sözle"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayIcon" "$INSTDIR\sozle.exe"
  WriteRegStr HKCU "${UNINSTALL}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL}" "URLInfoAbout" "https://github.com/atasanbratan/sozle"
  WriteRegStr HKCU "${UNINSTALL}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL}" "NoRepair" 1
  ; here, and not in the two below: what is not chosen any more has to go
  Delete "$DESKTOP\sözle.lnk"
  DeleteRegValue HKCU "${RUN}" "sozle"
SectionEnd

Section "$(desktop)" DESK
  CreateShortcut "$DESKTOP\sözle.lnk" "$INSTDIR\sozle.exe"
SectionEnd

Section /o "$(autostart)" START
  WriteRegStr HKCU "${RUN}" "sozle" '"$INSTDIR\sozle.exe" --hidden'
SectionEnd

; Over an installed sözle the choices begin as they are now.
Function .onInit
  ReadRegStr $0 HKCU "${UNINSTALL}" "InstallLocation"
  ${If} $0 != ""
  ${AndIfNot} ${FileExists} "$DESKTOP\sözle.lnk"
    !insertmacro UnselectSection ${DESK}
  ${EndIf}
  ReadRegStr $0 HKCU "${RUN}" "sozle"
  ${If} $0 != ""
    !insertmacro SelectSection ${START}
  ${EndIf}
FunctionEnd

Function .onInstSuccess
  ${IfNot} ${Silent}
    ; a sözle that was running may need a moment to end
    Exec '"$INSTDIR\sozle.exe" --updated'
  ${EndIf}
FunctionEnd

Section un.sozle
  !insertmacro remove "$INSTDIR\sozle.exe"
  Delete "$INSTDIR\sozle.old"
  Delete "$INSTDIR\sozle.new"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\sözle.lnk"
  Delete "$DESKTOP\sözle.lnk"
  ReadRegStr $0 HKCU "${RUN}" "sozle"
  ${If} $0 == '"$INSTDIR\sozle.exe" --hidden'
    DeleteRegValue HKCU "${RUN}" "sozle"
  ${EndIf}
  DeleteRegKey HKCU "${UNINSTALL}"
  MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "$(data)" /SD IDNO IDNO kept
  RMDir /r "$LOCALAPPDATA\sozle"
  kept:
SectionEnd
