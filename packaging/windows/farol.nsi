; makensis -DVERSION=0.1.0 -DEXE=path\to\farol.exe -DOUT=farol-setup.exe packaging/windows/farol.nsi
; Installs for the current user, so no administrator rights are needed.
Unicode true
!include "MUI2.nsh"
!include "FileFunc.nsh"

Name "Farol"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Farol"
InstallDirRegKey HKCU "Software\Farol" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Farol"
VIAddVersionKey "FileDescription" "Farol setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "MIT License"

!define MUI_ICON "..\..\assets\icon.ico"
!define MUI_UNICON "..\..\assets\icon.ico"
!define UNINST "Software\Microsoft\Windows\CurrentVersion\Uninstall\Farol"

!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\farol.exe"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Section "Farol" SecMain
  SectionIn RO
  SetOutPath "$INSTDIR"
  File "/oname=farol.exe" "${EXE}"
  File "/oname=LICENSE.txt" "..\..\LICENSE"
  File "/oname=FONT-LICENSE.txt" "..\..\assets\fonts\OFL.txt"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Farol.lnk" "$INSTDIR\farol.exe"
  WriteRegStr HKCU "Software\Farol" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINST}" "DisplayName" "Farol"
  WriteRegStr HKCU "${UNINST}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST}" "DisplayIcon" "$INSTDIR\farol.exe"
  WriteRegStr HKCU "${UNINST}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "${UNINST}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNINST}" "EstimatedSize" $0
SectionEnd

Section "Add $\"Open with Farol$\" to files and folders" SecMenu
  WriteRegStr HKCU "Software\Classes\*\shell\Farol" "" "Open with Farol"
  WriteRegStr HKCU "Software\Classes\*\shell\Farol" "Icon" "$INSTDIR\farol.exe"
  WriteRegStr HKCU "Software\Classes\*\shell\Farol\command" "" '"$INSTDIR\farol.exe" "%1"'
  WriteRegStr HKCU "Software\Classes\Directory\shell\Farol" "" "Open with Farol"
  WriteRegStr HKCU "Software\Classes\Directory\shell\Farol" "Icon" "$INSTDIR\farol.exe"
  WriteRegStr HKCU "Software\Classes\Directory\shell\Farol\command" "" '"$INSTDIR\farol.exe" "%1"'
SectionEnd

Section /o "Desktop shortcut" SecDesktop
  CreateShortcut "$DESKTOP\Farol.lnk" "$INSTDIR\farol.exe"
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\farol.exe"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\FONT-LICENSE.txt"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Farol.lnk"
  Delete "$DESKTOP\Farol.lnk"
  DeleteRegKey HKCU "Software\Classes\*\shell\Farol"
  DeleteRegKey HKCU "Software\Classes\Directory\shell\Farol"
  DeleteRegKey HKCU "${UNINST}"
  DeleteRegKey HKCU "Software\Farol"
SectionEnd
