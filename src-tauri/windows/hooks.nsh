; Uninstall: the "delete data" checkbox only clears %APPDATA% and %LOCALAPPDATA%\<identifier>.
; Hostdeck also keeps session logs and agent files under Documents\Hostdeck. ~/.ssh is never touched.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    SetShellVarContext current
    RmDir /r "$DOCUMENTS\Hostdeck"
    RmDir /r "$PROFILE\Documents\Hostdeck"
  ${EndIf}
!macroend
