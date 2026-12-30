; Inkcap Windows NSIS Installer (Modern UI 2)
!include "MUI2.nsh"
!include "LogicLib.nsh"

!ifndef APP_VERSION
  !define APP_VERSION "1.5.2"
!endif
!ifndef VARIANT_SUFFIX
  !define VARIANT_SUFFIX ""
!endif
!ifndef STAGE_DIR
  !define STAGE_DIR "..\..\dist\win-stage"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "..\..\dist\Inkcap-${APP_VERSION}${VARIANT_SUFFIX}-windows-x64-setup.exe"
!endif

Name "Inkcap ${APP_VERSION}"
OutFile "${OUT_FILE}"
Unicode True
InstallDir "$LOCALAPPDATA\Programs\Inkcap"
InstallDirRegKey HKCU "Software\Inkcap" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma

!define MUI_ICON "AppIcon.ico"
!define MUI_UNICON "AppIcon.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\inkcap.exe"
!define MUI_FINISHPAGE_RUN_TEXT "立即启动 Inkcap"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "English"

Section "Inkcap Core" SecCore
  SectionIn RO

  ; Gracefully stop any running Inkcap instance before overwriting binaries
  nsExec::Exec 'taskkill /IM inkcap.exe /F'
  nsExec::Exec 'taskkill /IM inkcap-rec.exe /F'
  Sleep 300

  SetOutPath "$INSTDIR"
  File "${STAGE_DIR}\inkcap.exe"
  File "${STAGE_DIR}\inkcap-rec.exe"
  File "${STAGE_DIR}\LICENSE"

  ; Check Evergreen WebView2 Runtime presence (optional for settings / AI / clipboard UI)
  ReadRegStr $0 HKLM "SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  ${If} $0 == ""
    ReadRegStr $0 HKCU "Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  ${EndIf}
  ${If} $0 == ""
    MessageBox MB_ICONINFORMATION|MB_YESNO "未检测到 Microsoft Edge WebView2 运行时。设置页、外接 AI 浮窗和剪贴板面板依赖该组件（截图、批注、贴图、OCR 和录屏不受影响）。是否前往微软官网下载？" IDYES open_wv2 IDNO skip_wv2
    open_wv2:
      ExecShell "open" "https://developer.microsoft.com/en-us/microsoft-edge/webview2/"
    skip_wv2:
  ${EndIf}

  CreateDirectory "$SMPROGRAMS\Inkcap"
  CreateShortcut "$SMPROGRAMS\Inkcap\Inkcap.lnk" "$INSTDIR\inkcap.exe"
  CreateShortcut "$SMPROGRAMS\Inkcap\卸载 Inkcap.lnk" "$INSTDIR\uninstall.exe"
  CreateShortcut "$DESKTOP\Inkcap.lnk" "$INSTDIR\inkcap.exe"

  WriteRegStr HKCU "Software\Inkcap" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Inkcap" "DisplayName" "Inkcap"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Inkcap" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Inkcap" "Publisher" "Inkcap"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Inkcap" "DisplayIcon" "$INSTDIR\inkcap.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Inkcap" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Inkcap" "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Inkcap" "NoRepair" 1

  WriteUninstaller "$INSTDIR\uninstall.exe"
SectionEnd

Section "Uninstall"
  nsExec::Exec 'taskkill /IM inkcap.exe /F'
  nsExec::Exec 'taskkill /IM inkcap-rec.exe /F'
  Sleep 300

  Delete "$INSTDIR\inkcap.exe"
  Delete "$INSTDIR\inkcap-rec.exe"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$DESKTOP\Inkcap.lnk"
  Delete "$SMPROGRAMS\Inkcap\Inkcap.lnk"
  Delete "$SMPROGRAMS\Inkcap\卸载 Inkcap.lnk"
  RMDir "$SMPROGRAMS\Inkcap"

  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Inkcap"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Inkcap"
  DeleteRegKey HKCU "Software\Inkcap"
SectionEnd
