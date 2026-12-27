Unicode True
!include "MUI2.nsh"
!include "x64.nsh"
!include "FileFunc.nsh"

Name "VortexVPN"
OutFile "C:\Users\ZYROX\Music\VortexVPN Installer\VortexVPN-Setup-1.0.16.exe"
InstallDir "$PROGRAMFILES64\VortexVPN"
InstallDirRegKey HKLM "Software\VortexVPN" "Install_Dir"
RequestExecutionLevel admin

SetCompressor /SOLID lzma
SetCompressorDictSize 32

!define APP_NAME "VortexVPN"
!define APP_VERSION "1.0.16"
!define APP_PUBLISHER "ZYROX"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\VortexVPN"

VIProductVersion "1.0.16.0"
VIAddVersionKey "ProductName" "VortexVPN Setup"
VIAddVersionKey "CompanyName" "ZYROX"
VIAddVersionKey "FileDescription" "VortexVPN Windows Installer"
VIAddVersionKey "FileVersion" "1.0.16.0"
VIAddVersionKey "ProductVersion" "1.0.16"
VIAddVersionKey "LegalCopyright" "ZYROX"

!define MUI_ICON "C:\Users\ZYROX\Music\VPN APP\src-tauri\icons\icon.ico"
!define MUI_UNICON "C:\Users\ZYROX\Music\VPN APP\src-tauri\icons\icon.ico"
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_BITMAP "C:\Users\ZYROX\Music\VPN APP\installer_build\header.bmp"
!define MUI_WELCOMEFINISHPAGE_BITMAP "C:\Users\ZYROX\Music\VPN APP\installer_build\welcome.bmp"
!define MUI_ABORTWARNING
!define MUI_WELCOMEPAGE_TITLE "Welcome to VortexVPN Setup"
!define MUI_WELCOMEPAGE_TEXT "This wizard installs VortexVPN (Full-System Shield, Zero-Leak Guard & Live Speed Telemetry) on your PC.$\r$\n$\r$\nYou can uninstall it cleanly anytime from Windows Control Panel or Settings."
!define MUI_FINISHPAGE_RUN "$INSTDIR\VortexVPN.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Launch VortexVPN now"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

Section "VortexVPN Core" SecMain
  SetRegView 64
  SetShellVarContext all

  ; Gracefully stop any running instances and clear prior firewall lock before updating
  nsExec::Exec 'taskkill.exe /F /IM VortexVPN.exe'
  nsExec::Exec 'taskkill.exe /F /IM sing-box.exe'
  nsExec::Exec 'netsh.exe advfirewall firewall delete rule name=VortexVPN_KillSwitch_IPv4'
  nsExec::Exec 'netsh.exe advfirewall firewall delete rule name=VortexVPN_KillSwitch_IPv6'
  Sleep 400

  SetOutPath "$INSTDIR"
  File /oname=VortexVPN.exe "C:\Users\ZYROX\Music\VPN APP\src-tauri\target\release\vortex_vpn.exe"
  File "C:\Users\ZYROX\Music\VPN APP\installer_build\installed.flag"

  SetOutPath "$INSTDIR\core"
  File "C:\Users\ZYROX\Music\VPN APP\core\sing-box.exe"
  File "C:\Users\ZYROX\Music\VPN APP\core\wintun.dll"

  ; Shortcuts
  CreateDirectory "$SMPROGRAMS\VortexVPN"
  CreateShortcut "$SMPROGRAMS\VortexVPN\VortexVPN.lnk" "$INSTDIR\VortexVPN.exe" "" "$INSTDIR\VortexVPN.exe" 0
  CreateShortcut "$SMPROGRAMS\VortexVPN\Uninstall VortexVPN.lnk" "$INSTDIR\Uninstall.exe" "" "$INSTDIR\Uninstall.exe" 0
  CreateShortcut "$DESKTOP\VortexVPN.lnk" "$INSTDIR\VortexVPN.exe" "" "$INSTDIR\VortexVPN.exe" 0

  ; Uninstaller + Control Panel Add/Remove Programs Registration
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKLM "Software\VortexVPN" "Install_Dir" "$INSTDIR"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKLM "${UNINST_KEY}" "Publisher" "${APP_PUBLISHER}"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\VortexVPN.exe,0"
  WriteRegStr HKLM "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${UNINST_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKLM "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKLM "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINST_KEY}" "NoRepair" 1

  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKLM "${UNINST_KEY}" "EstimatedSize" $0
SectionEnd

Function .onInstSuccess
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/RELAUNCH" $R1
  IfErrors +2 0
    Exec '"$INSTDIR\VortexVPN.exe"'
FunctionEnd

Section "Uninstall"
  SetRegView 64
  SetShellVarContext all

  ; Stop running processes and restore normal network rules before uninstalling
  nsExec::Exec 'taskkill.exe /F /IM VortexVPN.exe'
  nsExec::Exec 'taskkill.exe /F /IM sing-box.exe'
  nsExec::Exec 'netsh.exe advfirewall firewall delete rule name=VortexVPN_KillSwitch_IPv4'
  nsExec::Exec 'netsh.exe advfirewall firewall delete rule name=VortexVPN_KillSwitch_IPv6'
  nsExec::Exec 'reg.exe add "HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings" /v ProxyEnable /t REG_DWORD /d 0 /f'
  Sleep 400

  Delete "$INSTDIR\VortexVPN.exe"
  Delete "$INSTDIR\installed.flag"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir /r "$INSTDIR\core"
  RMDir "$INSTDIR"

  RMDir /r "$SMPROGRAMS\VortexVPN"
  Delete "$DESKTOP\VortexVPN.lnk"
  RMDir /r "$LOCALAPPDATA\VortexVPN"

  DeleteRegKey HKLM "${UNINST_KEY}"
  DeleteRegKey HKLM "Software\VortexVPN"
SectionEnd
