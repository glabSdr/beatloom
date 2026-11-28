; Beatloom Windows installer (NSIS 3). Built by scripts/release/package-windows.sh:
;   makensis -DVERSION=<v> -DARCH=<x64|arm64> -DEXE=<beatloom.exe> -DOUTFILE=<setup.exe> installer.nsi
; Per-machine install into Program Files, Start-menu shortcut, uninstaller, Apps & Features entry.
; The WebView2 runtime ships with Windows 10 and 11.
Unicode true
!include "MUI2.nsh"
!include "x64.nsh"

Name "Beatloom ${VERSION}"
OutFile "${OUTFILE}"
InstallDir "$PROGRAMFILES64\Beatloom"
InstallDirRegKey HKLM "Software\Beatloom" "InstallDir"
RequestExecutionLevel admin
SetCompressor /SOLID lzma

!define UNINST "Software\Microsoft\Windows\CurrentVersion\Uninstall\Beatloom"
!insertmacro MUI_PAGE_LICENSE "..\..\LICENSE"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  ; 64-bit registry view on both x64 and ARM64 Windows.
  SetRegView 64
  !if "${ARCH}" == "arm64"
    ${IfNot} ${IsNativeARM64}
      MessageBox MB_ICONSTOP "This installer is for Windows on ARM. Download the x64 installer instead."
      Abort
    ${EndIf}
  !else
    ${IfNot} ${RunningX64}
      MessageBox MB_ICONSTOP "Beatloom needs 64-bit Windows."
      Abort
    ${EndIf}
  !endif
FunctionEnd

Section "Beatloom" Main
  SetOutPath "$INSTDIR"
  File "/oname=beatloom.exe" "${EXE}"
  File "/oname=LICENSE.txt" "..\..\LICENSE"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Beatloom.lnk" "$INSTDIR\beatloom.exe"
  WriteRegStr HKLM "Software\Beatloom" "InstallDir" "$INSTDIR"
  WriteRegStr HKLM "${UNINST}" "DisplayName" "Beatloom"
  WriteRegStr HKLM "${UNINST}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${UNINST}" "Publisher" "Beatloom contributors"
  WriteRegStr HKLM "${UNINST}" "DisplayIcon" "$INSTDIR\beatloom.exe"
  WriteRegStr HKLM "${UNINST}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKLM "${UNINST}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINST}" "NoRepair" 1
SectionEnd

Function un.onInit
  SetRegView 64
FunctionEnd

Section "Uninstall"
  Delete "$SMPROGRAMS\Beatloom.lnk"
  Delete "$INSTDIR\beatloom.exe"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKLM "${UNINST}"
  DeleteRegKey HKLM "Software\Beatloom"
SectionEnd
