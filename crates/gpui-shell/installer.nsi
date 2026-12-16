Unicode true
RequestExecutionLevel user
; 按文件解压到目标盘，避免在系统临时目录再缓存整份应用。
SetCompressor lzma
AllowSkipFiles off
!include "MUI2.nsh"
!include "LogicLib.nsh"

; 单独的安装目录、开始菜单和卸载项。试用包不注册正式版的文件夹右键菜单。
!define PRODUCT "Krosna GPUI Preview"
!define BINARY "Krosna-GPUI.exe"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\com.krosna.gpui.preview"
Name "${PRODUCT}"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\${PRODUCT}"
InstallDirRegKey HKCU "${UNINSTALL_KEY}" "InstallLocation"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${PRODUCT}"
VIAddVersionKey "FileDescription" "${PRODUCT} Setup"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "Krosna"
!define MUI_ICON "..\..\src-tauri\icons\icon.ico"
!define MUI_UNICON "..\..\src-tauri\icons\icon.ico"
!define MUI_ABORTWARNING
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\${BINARY}"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Japanese"

LangString NoSpace ${LANG_SIMPCHINESE} "安装目录所在磁盘空间不足。请释放空间或选择其他磁盘。"
LangString NoSpace ${LANG_ENGLISH} "The installation drive is full. Free up space or select another drive."
LangString NoSpace ${LANG_JAPANESE} "インストール先の空き容量が不足しています。空き容量を増やすか、別のドライブを選択してください。"
LangString CannotReplace ${LANG_SIMPCHINESE} "无法写入 $INSTDIR\${BINARY}。请退出该目录中正在运行的程序，或选择可写目录。"
LangString CannotReplace ${LANG_ENGLISH} "Cannot write $INSTDIR\${BINARY}. Close the app running from that folder or choose a writable folder."
LangString CannotReplace ${LANG_JAPANESE} "$INSTDIR\${BINARY} に書き込めません。このフォルダーから実行中のアプリを終了するか、書き込み可能なフォルダーを選択してください。"

Var StagedExe

Section "-Install" MainSection
  SetShellVarContext current
  ClearErrors
  SetOutPath "$INSTDIR"
  IfErrors write_failed
  ; 目录页检查交互安装。静默安装及开始解压前也按实际卷剩余空间复查。
  AddSize 1024
  Call CheckSpace
  GetTempFileName $StagedExe "$INSTDIR"
  IfErrors write_failed
  File "/oname=$StagedExe" "${APP_EXE}"
  ; 同盘替换，磁盘写满或旧程序仍在运行时保留原有 EXE。
  System::Call 'kernel32::MoveFileExW(w "$StagedExe", w "$INSTDIR\${BINARY}", i 1) i.r0'
  StrCmp $0 0 write_failed
  StrCpy $StagedExe ""
  File /oname=LICENSE-GPUI.txt "..\..\LICENSE"
  WriteUninstaller "$INSTDIR\Uninstall-Krosna-GPUI.exe"
  CreateShortcut "$SMPROGRAMS\${PRODUCT}.lnk" "$INSTDIR\${BINARY}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${PRODUCT}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${BINARY}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall-Krosna-GPUI.exe"'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  Goto done
  write_failed:
    SetErrorLevel 5
    MessageBox MB_ICONSTOP|MB_OK "$(CannotReplace)" /SD IDOK
    Abort
  done:
SectionEnd

Function CheckSpace
  SectionGetSize ${MainSection} $0
  System::Int64Op $0 * 1024
  Pop $0
  System::Call 'kernel32::GetDiskFreeSpaceExW(w "$INSTDIR", *l .r1, p 0, p 0) i.r2'
  ${If} $2 != 0
  ${AndIf} $1 L< $0
    SetErrorLevel 112
    MessageBox MB_ICONSTOP|MB_OK "$(NoSpace)" /SD IDOK
    Abort
  ${EndIf}
FunctionEnd

Function .onInstFailed
  StrCmp $StagedExe "" +2
    Delete "$StagedExe"
FunctionEnd

Section "Uninstall"
  SetShellVarContext current
  ClearErrors
  Delete "$INSTDIR\${BINARY}"
  IfErrors 0 +2
    Abort
  Delete "$SMPROGRAMS\${PRODUCT}.lnk"
  Delete "$INSTDIR\LICENSE-GPUI.txt"
  Delete "$INSTDIR\Uninstall-Krosna-GPUI.exe"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  RMDir "$INSTDIR"
SectionEnd
