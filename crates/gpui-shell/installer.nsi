Unicode true
RequestExecutionLevel user
; 按文件解压到目标盘，避免在系统临时目录再缓存整份应用。
SetCompressor lzma
AllowSkipFiles off
!include "MUI2.nsh"
!include "LogicLib.nsh"

!define PRODUCT "Krosna"
!define BINARY "Krosna.exe"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\com.krosna.desktop"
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
!define MUI_ICON "assets\icons\icon.ico"
!define MUI_UNICON "assets\icons\icon.ico"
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
LangString CloseRunning ${LANG_SIMPCHINESE} "检测到 Krosna 正在运行。是否自动关闭并继续？"
LangString CloseRunning ${LANG_ENGLISH} "Krosna is currently running. Close it automatically and continue?"
LangString CloseRunning ${LANG_JAPANESE} "Krosna が実行中です。自動的に終了して続行しますか？"
LangString ForceCloseRunning ${LANG_SIMPCHINESE} "Krosna 仍在运行（可能在后台或系统托盘中）。是否强制关闭并继续？"
LangString ForceCloseRunning ${LANG_ENGLISH} "Krosna is still running (it may be in the background or system tray). Force close it and continue?"
LangString ForceCloseRunning ${LANG_JAPANESE} "Krosna はまだ実行中です（バックグラウンドまたはシステムトレイにある可能性があります）。強制終了して続行しますか？"

Var StagedExe

; 只检查并关闭从 $INSTDIR 运行的 Krosna.exe，避免误关其他目录的预览进程。
!macro DefineRunProcessControl UN
Function ${UN}RunProcessControl
  Pop $0
  System::Call 'kernel32::SetEnvironmentVariableW(w "KROSNA_TARGET_EXE", w "$INSTDIR\${BINARY}")'
  System::Call 'kernel32::SetEnvironmentVariableW(w "KROSNA_CLOSE_MODE", w "$0")'
  nsExec::ExecToStack '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command "$$t=[IO.Path]::GetFullPath($$env:KROSNA_TARGET_EXE);$$m=$$env:KROSNA_CLOSE_MODE;$$f={@(Get-Process -EA 0|Where-Object{try{$$_.Path -and [IO.Path]::GetFullPath($$_.Path) -ieq $$t}catch{$$false}})};$$p=&$$f;if($$m -eq 'check'){if($$p.Count -gt 0){exit 10};exit 0};if($$m -eq 'graceful'){foreach($$x in $$p){try{$$null=$$x.CloseMainWindow()}catch{}};$$w=6}else{foreach($$x in $$p){Stop-Process -Id $$x.Id -Force -EA 0};$$w=3};$$d=(Get-Date).AddSeconds($$w);while((&$$f).Count -gt 0 -and (Get-Date) -lt $$d){Start-Sleep -Milliseconds 200};if((&$$f).Count -gt 0){exit 10};exit 0"'
  Pop $0
  Pop $1
  System::Call 'kernel32::SetEnvironmentVariableW(w "KROSNA_TARGET_EXE", p 0)'
  System::Call 'kernel32::SetEnvironmentVariableW(w "KROSNA_CLOSE_MODE", p 0)'
  Push $0
FunctionEnd

Function ${UN}EnsureAppClosed
  Push "check"
  Call ${UN}RunProcessControl
  Pop $0
  StrCmp $0 "10" 0 +2
    Goto prompt_close
  Return
  prompt_close:
    MessageBox MB_ICONQUESTION|MB_YESNO "$(CloseRunning)" /SD IDYES IDYES do_graceful
    SetErrorLevel 5
    Abort
  do_graceful:
    Push "graceful"
    Call ${UN}RunProcessControl
    Pop $0
    StrCmp $0 "10" 0 +2
      Goto prompt_force
    Return
  prompt_force:
    MessageBox MB_ICONEXCLAMATION|MB_YESNO "$(ForceCloseRunning)" /SD IDYES IDYES do_force
    SetErrorLevel 5
    Abort
  do_force:
    Push "force"
    Call ${UN}RunProcessControl
    Pop $0
    StrCmp $0 "10" 0 +2
      Goto still_running
    Return
  still_running:
    SetErrorLevel 5
    MessageBox MB_ICONSTOP|MB_OK "$(CannotReplace)" /SD IDOK
    Abort
FunctionEnd
!macroend

!insertmacro DefineRunProcessControl ""
!insertmacro DefineRunProcessControl "un."

Section "-Install" MainSection
  SetShellVarContext current
  ClearErrors
  SetOutPath "$INSTDIR"
  IfErrors write_failed
  AddSize 1024
  Call CheckSpace
  GetTempFileName $StagedExe "$INSTDIR"
  IfErrors write_failed
  File "/oname=$StagedExe" "${APP_EXE}"
  ; 先完成解压，再提示关闭旧进程并原子替换，避免解压期间让用户干等。
  Call EnsureAppClosed
  ; 同盘替换，并短暂重试以避开进程刚退出时的句柄释放延迟或杀软扫描。
  StrCpy $1 0
  replace_retry:
    System::Call 'kernel32::MoveFileExW(w "$StagedExe", w "$INSTDIR\${BINARY}", i 1) i.r0'
    StrCmp $0 0 0 replaced
    IntOp $1 $1 + 1
    IntCmp $1 5 write_failed 0 write_failed
    Sleep 250
    Goto replace_retry
  replaced:
  StrCpy $StagedExe ""
  File /oname=LICENSE.txt "..\..\LICENSE"
  WriteUninstaller "$INSTDIR\Uninstall-Krosna.exe"
  CreateShortcut "$SMPROGRAMS\${PRODUCT}.lnk" "$INSTDIR\${BINARY}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${PRODUCT}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${BINARY}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall-Krosna.exe"'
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
  Call un.EnsureAppClosed
  ClearErrors
  Delete "$INSTDIR\${BINARY}"
  IfErrors 0 +2
    Abort
  Delete "$SMPROGRAMS\${PRODUCT}.lnk"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\Uninstall-Krosna.exe"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  RMDir "$INSTDIR"
SectionEnd
