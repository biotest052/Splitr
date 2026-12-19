Unicode true
RequestExecutionLevel user
ManifestDPIAware true
Name "SPLITR"
InstallDir "$LOCALAPPDATA\Programs\SPLITR"

!include "MUI2.nsh"
!include "x64.nsh"
!include "WinVer.nsh"

!ifndef PAYLOAD
  !error "Pass PAYLOAD as the directory containing splitr.exe and the license files."
!endif
!ifndef OUTPUT
  !define OUTPUT "SPLITR-Windows-x64-Setup.exe"
!endif

OutFile "${OUTPUT}"
!insertmacro MUI_PAGE_LICENSE "${PAYLOAD}\LICENSE.txt"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  ${IfNot} ${AtLeastWin10}
    MessageBox MB_ICONSTOP "SPLITR requires Windows 10 or later."
    Abort
  ${EndIf}
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "SPLITR requires a 64-bit Windows installation."
    Abort
  ${EndIf}
  SetShellVarContext current
FunctionEnd

Section "SPLITR"
  SetOutPath "$INSTDIR"
  File "${PAYLOAD}\splitr.exe"
  File "${PAYLOAD}\LICENSE.txt"
  File "${PAYLOAD}\IBM-Plex-Sans-LICENSE.txt"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateDirectory "$SMPROGRAMS\SPLITR"
  CreateShortcut "$SMPROGRAMS\SPLITR\SPLITR.lnk" "$INSTDIR\splitr.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\SPLITR" "DisplayName" "SPLITR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\SPLITR" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\SPLITR" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\SPLITR" "DisplayIcon" "$INSTDIR\splitr.exe"
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\SPLITR" "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\SPLITR" "NoRepair" 1
SectionEnd

Section "Uninstall"
  SetShellVarContext current
  Delete "$SMPROGRAMS\SPLITR\SPLITR.lnk"
  RMDir "$SMPROGRAMS\SPLITR"
  Delete "$INSTDIR\splitr.exe"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\IBM-Plex-Sans-LICENSE.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\SPLITR"
SectionEnd
