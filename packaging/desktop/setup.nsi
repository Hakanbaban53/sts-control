; Windows setup for the current user, without administrator rights: the app, or the web version. `cargo sts package` runs it with
;   makensis /DTITLE=<name> /DEXE=<program> /DVERSION=<version> /DFILES=<folder> /DOUT=<setup.exe> [/DPARAMS=<arguments of the shortcut>] setup.nsi
; /S installs without questions: that is how the app updates itself (sts_core::updater); it opens the app again by itself.
Unicode true
ManifestDPIAware true
SetCompressor /SOLID lzma
RequestExecutionLevel user
!include MUI2.nsh
!include LogicLib.nsh
!include FileFunc.nsh
!ifndef PARAMS
  !define PARAMS ""
!endif
!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\${TITLE}"

Name "${TITLE}"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\${TITLE}"
InstallDirRegKey HKCU "${UNINSTALL}" "InstallLocation"
!define MUI_ICON "icon.ico"
!define MUI_UNICON "icon.ico"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"
!define MUI_FINISHPAGE_RUN_PARAMETERS "${PARAMS}"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Turkish"
!insertmacro MUI_LANGUAGE "German"
LangString OPEN ${LANG_ENGLISH} "${TITLE} is open. Close it, then try again."
LangString OPEN ${LANG_TURKISH} "${TITLE} açık. Kapatıp yeniden deneyin."
LangString OPEN ${LANG_GERMAN} "${TITLE} ist geöffnet. Schließen Sie es und versuchen Sie es erneut."

; A program that runs cannot be written to. After an update it takes a moment until the old one is gone; without questions it is waited
; for half a minute, then nothing is changed.
!macro WAIT UN
Function ${UN}Wait
  StrCpy $1 0
  ${DoWhile} ${FileExists} "$INSTDIR\${EXE}"
    ClearErrors
    FileOpen $0 "$INSTDIR\${EXE}" a
    ${IfNot} ${Errors}
      FileClose $0
      ${Break}
    ${EndIf}
    IntOp $1 $1 + 1
    ${If} $1 > 60
      SetErrorLevel 3
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(OPEN)" /SD IDCANCEL IDRETRY again
      Abort
      again:
      StrCpy $1 0
    ${EndIf}
    Sleep 500
  ${Loop}
FunctionEnd
!macroend
!insertmacro WAIT ""
!insertmacro WAIT "un."

Section
  Call Wait
  SetOutPath "$INSTDIR"
  File /r "${FILES}\*"
  FileOpen $0 "$INSTDIR\installed-by.txt" w
  FileWrite $0 "setup"
  FileClose $0
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\${TITLE}.lnk" "$INSTDIR\${EXE}" "${PARAMS}" "$INSTDIR\icon.ico"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayName" "${TITLE}"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayIcon" "$INSTDIR\icon.ico"
  WriteRegStr HKCU "${UNINSTALL}" "Publisher" "Steels Control"
  WriteRegStr HKCU "${UNINSTALL}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "${UNINSTALL}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNINSTALL}" "EstimatedSize" $0
SectionEnd

; The settings, the pairing keys and the logs are elsewhere (%APPDATA%\steels-control) and stay. In the folder of the app only what the setup
; put there is removed: a folder chosen by hand can hold files of the user.
Section Uninstall
  Call un.Wait
  !include "${LIST}"
  Delete "$INSTDIR\installed-by.txt"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${TITLE}.lnk"
  DeleteRegKey HKCU "${UNINSTALL}"
SectionEnd
