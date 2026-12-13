; Machine installer: upgrades the selected installation in place.
Unicode true
!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"
!include "TextFunc.nsh"
!include "x64.nsh"
!include "WinVer.nsh"
!ifndef CONTENT
  !error "Verified product CONTENT required"
!endif
!ifndef OUTPUT
  !error "OUTPUT required"
!endif
!ifndef VERSION
  !error "VERSION required"
!endif
!ifndef RENDERER
  !error "RENDERER required"
!endif
Name "Velo"
OutFile "${OUTPUT}"
; Only a command-line /D has initialized $INSTDIR when .onInit runs.
InstallDir ""
RequestExecutionLevel admin
ManifestDPIAware true
SetCompressor /SOLID lzma
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Velo"
VIAddVersionKey "FileDescription" "Velo 安装程序"
VIAddVersionKey "Comments" "Renderer: ${RENDERER}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "CompanyName" "HBLADEH"
VIAddVersionKey "LegalCopyright" "Copyright (c) HBLADEH"
!insertmacro MUI_PAGE_WELCOME
!define MUI_DIRECTORYPAGE_TEXT_TOP "安装或更新所选目录中的 Velo。使用新路径时，请直接输入完整路径，由安装程序创建文件夹。"
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE CheckInstallDirectory
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"
Var PowerShell
Var Parameters
Var Option
Var Operation
Var FailureMessage
Function .onInit
  SetRegView 64
  ${IfNot} ${IsNativeAMD64}
    SetErrorLevel 20
    Quit
  ${EndIf}
  ${IfNot} ${AtLeastWin10}
    SetErrorLevel 20
    Quit
  ${EndIf}
  ${If} $INSTDIR != ""
    Return
  ${EndIf}
  StrCpy $INSTDIR "$PROGRAMFILES64\Velo"
  ${If} ${Silent}
    ; Both app updaters pass /D. Preserve the installation for /S alone too.
    ReadRegStr $0 HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\HBLADEHVelo" "UninstallString"
    StrCpy $1 $0 1
    StrCpy $2 $0 15 -15
    ${If} $1 == '$\"'
    ${AndIf} $2 == '\uninstall.exe$\"'
      StrCpy $INSTDIR $0 -15 1
    ${EndIf}
  ${EndIf}
FunctionEnd
!macro SetPowerShell
  ; PowerShell 7 callers can export incompatible module paths to Windows
  ; PowerShell 5.1. Let the child initialize its own built-in modules.
  System::Call 'kernel32::SetEnvironmentVariableW(w "PSModulePath", p 0)'
  StrCpy $PowerShell "$SYSDIR\WindowsPowerShell\v1.0\powershell.exe"
  ${If} ${RunningX64}
    StrCpy $PowerShell "$WINDIR\Sysnative\WindowsPowerShell\v1.0\powershell.exe"
  ${EndIf}
!macroend
Function CheckInstallDirectory
  ; Browse can append a backslash which would escape the closing argument quote.
  trim_directory:
    StrCpy $0 $INSTDIR 1 -1
    StrCmp $0 "\" 0 directory_trimmed
    StrCpy $INSTDIR $INSTDIR -1
    Goto trim_directory
  directory_trimmed:
  InitPluginsDir
  SetOutPath "$PLUGINSDIR"
  ClearErrors
  File /oname=machine-install.ps1 "${CONTENT}\machine-install.ps1"
  ${If} ${Errors}
    MessageBox MB_OK|MB_ICONSTOP "无法解压目录检查脚本。请检查系统临时目录后重试。"
    Abort
  ${EndIf}
  Delete "$PLUGINSDIR\directory-check.txt"
  !insertmacro SetPowerShell
  nsExec::Exec '$\"$PowerShell$\" -NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -File $\"$PLUGINSDIR\machine-install.ps1$\" -Action CheckDirectory -InstallDirectory $\"$INSTDIR$\" -DirectoryCheckResult $\"$PLUGINSDIR\directory-check.txt$\"'
  Pop $0
  ${If} $0 == 0
    Return
  ${EndIf}
  StrCpy $2 ""
  StrCpy $3 ""
  ClearErrors
  FileOpen $1 "$PLUGINSDIR\directory-check.txt" r
  ${IfNot} ${Errors}
    FileReadUTF16LE $1 $2
    FileReadUTF16LE $1 $3
    FileClose $1
    ${TrimNewLines} $2 $2
  ${EndIf}
  ${Switch} $0
    ${Case} 34
      StrCpy $FailureMessage "请选择本地固定磁盘上的 NTFS 或 ReFS 文件夹，并使用完整路径。"
      ${Break}
    ${Case} 35
      ${Switch} $2
        ${Case} "owner"
          StrCpy $FailureMessage "此位置的所有者必须是管理员组、SYSTEM 或 TrustedInstaller。"
          ${Break}
        ${Case} "permissions"
          StrCpy $FailureMessage "普通用户可修改或替换此位置中的安装文件。"
          ${Break}
        ${Case} "link"
          StrCpy $FailureMessage "安装路径包含目录链接或挂载点。"
          ${Break}
        ${Default}
          StrCpy $FailureMessage "无法读取此位置，或路径已被同名文件占用。"
      ${EndSwitch}
      StrCpy $FailureMessage "$FailureMessage$\r$\n请选择其他位置，或直接输入尚未创建的路径，例如 C:\VeloApps\Velo。"
      ${Break}
    ${Default}
      StrCpy $FailureMessage "无法运行 Windows PowerShell 目录检查。请检查本机的安全策略后重试。"
  ${EndSwitch}
  ${If} $3 != ""
    StrCpy $FailureMessage "$FailureMessage$\r$\n$\r$\n检查位置：$3"
  ${EndIf}
  Delete "$PLUGINSDIR\directory-check.txt"
  MessageBox MB_OK|MB_ICONSTOP "$FailureMessage"
  Abort
FunctionEnd
!macro FailureFunction PREFIX INSTALL
Function ${PREFIX}ReportFailure
  ${Switch} $0
    ${Case} 1
    ${Case} "error"
    ${Case} "timeout"
      StrCpy $FailureMessage "无法完成 Windows PowerShell 安装脚本。请查看下方详细信息和本机的安全策略。"
      ${Break}
    ${Case} 22
      StrCpy $FailureMessage "无法解压安装文件。请检查系统临时目录的剩余空间和写入权限。"
      ${Break}
    ${Case} 31
      StrCpy $FailureMessage "操作失败，已恢复操作前的程序和注册信息。请查看下方详细信息。"
      ${Break}
    ${Case} 32
      StrCpy $FailureMessage "有待恢复的安装记录。请让相关磁盘保持连接，查看下方详细信息后重试。"
      ${Break}
    ${Case} 33
      StrCpy $FailureMessage "另一个 Velo 安装或卸载正在进行，请等待完成后再试。"
      ${Break}
    ${Case} 34
      StrCpy $FailureMessage "安装目录无效。请选择本地固定磁盘上的 NTFS 或 ReFS 文件夹。"
      ${Break}
    ${Case} 35
      StrCpy $FailureMessage "目录类型或权限不符合安装要求。请查看下方详细信息。"
      ${Break}
    ${Case} 36
      StrCpy $FailureMessage "Velo 正在运行或程序文件被占用。请从托盘退出 Velo，释放占用后重试。"
      ${Break}
    ${Case} 37
      StrCpy $FailureMessage "无法确认旧版 Velo 的程序或卸载记录。请先用 Windows 的「已安装的应用」卸载旧版，再重新安装。"
      ${Break}
    ${Case} 38
      StrCpy $FailureMessage "安装文件未通过校验。请从 Velo 的 GitHub 发行页重新下载安装包。"
      ${Break}
    ${Case} 39
      StrCpy $FailureMessage "所选目录与现有安装冲突。请选用现有安装目录，或另选一个空文件夹。"
      ${Break}
    ${Case} 40
      StrCpy $FailureMessage "没有找到可用的 Go 版回退快照。"
      ${Break}
    ${Default}
      StrCpy $FailureMessage "操作未完成。请查看下方详细信息中的失败原因。"
  ${EndSwitch}
  SetErrorLevel 30
  ${If} $0 == 22
  ${OrIf} $0 == 33
    SetErrorLevel $0
  !if ${INSTALL} = 1
  ; Forward documented machine-install.ps1 failures to the update helper.
  ${ElseIf} $0 >= 31
  ${AndIf} $0 <= 40
    SetErrorLevel $0
  !endif
  ${EndIf}
  IfSilent report_failure_done
  SetDetailsView show
  DetailPrint "$FailureMessage [$0]"
  MessageBox MB_OK|MB_ICONSTOP "$FailureMessage"
report_failure_done:
FunctionEnd
!macroend
!insertmacro FailureFunction "" 1
!insertmacro FailureFunction "un." 0
Section "Install"
  InitPluginsDir
  SetOutPath "$PLUGINSDIR\payload"
  ClearErrors
  File /r "${CONTENT}\*"
  WriteUninstaller "$PLUGINSDIR\payload\uninstall.exe"
  ${If} ${Errors}
    StrCpy $0 22
    Call ReportFailure
    Abort
  ${EndIf}
  !insertmacro SetPowerShell
  nsExec::ExecToLog '$\"$PowerShell$\" -NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -File $\"$PLUGINSDIR\payload\machine-install.ps1$\" -Action Install -InstallDirectory $\"$INSTDIR$\" -Payload $\"$PLUGINSDIR\payload$\"'
  Pop $0
  ${If} $0 != 0
    Call ReportFailure
    Abort
  ${EndIf}
  SetErrorLevel 0
SectionEnd
Section "Uninstall"
  InitPluginsDir
  SetOutPath "$PLUGINSDIR"
  File /oname=machine-install.ps1 "${CONTENT}\machine-install.ps1"
  StrCpy $Operation "Uninstall"
  ${GetParameters} $Parameters
  ClearErrors
  ${GetOptions} $Parameters "/ROLLBACK" $Option
  ${IfNot} ${Errors}
    StrCpy $Operation "Rollback"
  ${Else}
    IfFileExists "$INSTDIR\.velo-rollback\original-go\snapshot.json" 0 no_choice
    IfSilent no_choice
    MessageBox MB_YESNOCANCEL|MB_ICONQUESTION "是否回退至安装前保留的 Go 版本？$\r$\n是：回退 Go（保留当前用户数据）。$\r$\n否：卸载 Rust（保留用户数据与程序恢复档案）。" IDYES rollback IDNO no_choice
    SetErrorLevel 1
    Quit
    rollback:
      StrCpy $Operation "Rollback"
    no_choice:
  ${EndIf}
  !insertmacro SetPowerShell
  nsExec::ExecToLog '$\"$PowerShell$\" -NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -File $\"$PLUGINSDIR\machine-install.ps1$\" -Action $Operation -InstallDirectory $\"$INSTDIR$\"'
  Pop $0
  ${If} $0 != 0
    Call un.ReportFailure
    Abort
  ${EndIf}
  SetErrorLevel 0
SectionEnd
