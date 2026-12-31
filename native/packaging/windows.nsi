; Installs Loquara for one person, without administrator rights: makensis -DVERSION=1.2.3 packaging/windows.nsi
Unicode true
!include MUI2.nsh

!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\io.loquara.native"
!define RUN "Software\Microsoft\Windows\CurrentVersion\Run"

Name "Loquara"
OutFile "..\Loquara-Windows-x64-setup.exe"
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\Loquara"
SetCompressor /SOLID lzma
ManifestDPIAware true
VIProductVersion "${VERSION}.0"
VIAddVersionKey ProductName "Loquara"
VIAddVersionKey FileDescription "Loquara"
VIAddVersionKey FileVersion "${VERSION}"
VIAddVersionKey LegalCopyright "Apache-2.0"

!define MUI_ICON "loquara.ico"
!define MUI_UNICON "loquara.ico"
!define MUI_FINISHPAGE_RUN "$INSTDIR\Loquara.exe"
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Polish"

LangString RUNNING ${LANG_ENGLISH} "Loquara is running. Quit it from its icon next to the clock, then try again."
LangString RUNNING ${LANG_POLISH} "Loquara jest uruchomiona. Zakończ ją z ikony obok zegara i spróbuj ponownie."

; Windows does not let go of a program that runs.
!macro RemoveProgram
  retry:
    ClearErrors
    Delete "$INSTDIR\Loquara.exe"
    IfErrors 0 removed
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(RUNNING)" /SD IDCANCEL IDRETRY retry
    SetErrorLevel 2
    Quit
  removed:
!macroend

Section
  !insertmacro RemoveProgram
  SetOutPath "$INSTDIR"
  File "/oname=Loquara.exe" "..\target\release\loquara.exe"
  File "/oname=LICENSE.txt" "..\..\LICENSE"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Loquara.lnk" "$INSTDIR\Loquara.exe"
  WriteRegStr HKCU "${UNINSTALL}" DisplayName "Loquara"
  WriteRegStr HKCU "${UNINSTALL}" DisplayVersion "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL}" DisplayIcon "$INSTDIR\Loquara.exe"
  WriteRegStr HKCU "${UNINSTALL}" UninstallString '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL}" QuietUninstallString '"$INSTDIR\Uninstall.exe" /S'
  WriteRegStr HKCU "${UNINSTALL}" URLInfoAbout "https://github.com/NikodemNowak/loquara"
  WriteRegDWORD HKCU "${UNINSTALL}" NoModify 1
  WriteRegDWORD HKCU "${UNINSTALL}" NoRepair 1
SectionEnd

; Notes and speech models stay.
Section Uninstall
  !insertmacro RemoveProgram
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Loquara.lnk"
  DeleteRegKey HKCU "${UNINSTALL}"
  DeleteRegValue HKCU "${RUN}" "io.loquara.native"
SectionEnd
