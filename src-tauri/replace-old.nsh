; Up to 0.1.1 this app was called Nexa Launcher. Windows takes a new name for
; another app, so the setup removes the old one itself. Settings stay, because
; both keep them under the identifier in tauri.conf.json.

!define OLDNAME "Nexa Launcher"
Var OldFolder

!macro NSIS_HOOK_PREINSTALL
  ReadRegStr $OldFolder HKCU "${WINDOWSUNINSTKEY}\${OLDNAME}" "InstallLocation"
  ${If} $OldFolder != ""
    StrCpy $OldFolder $OldFolder -1 1   ; it's kept in quotes
    ; Asks to close it first, before anything changes.
    !insertmacro CheckIfAppIsRunning "$OldFolder\nexa-launcher.exe" "${OLDNAME}"
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ${If} $OldFolder != ""
  ${AndIf} ${FileExists} "$OldFolder\uninstall.exe"
    ; With _? it runs in place, so this can wait for it. It then can't remove itself.
    ExecWait '"$OldFolder\uninstall.exe" /S _?=$OldFolder'
    ${If} ${FileExists} "$OldFolder\nexa-launcher.exe"
      MessageBox MB_OK "${OLDNAME}, the old name of ${PRODUCTNAME}, is still here. You can remove it in Windows Settings, under Apps." /SD IDOK
    ${Else}
      Delete "$OldFolder\uninstall.exe"
      RMDir "$OldFolder"
      DeleteRegKey HKCU "${MANUKEY}\${OLDNAME}"
    ${EndIf}
  ${EndIf}
!macroend
