; NSIS hooks of the Windows setup (docs/release.md).
; Uninstalling Gitoodo also removes its background service: the per-user scheduled task
; "Gitoodo\Daemon" and the stable CLI copy it runs (crates/core/src/service_install.rs). An update
; (/UPDATE, the new setup replacing the old one) keeps the service, which already runs the stable
; copy. Settings, tokens and cloned repositories stay unless the user ticks "delete app data";
; scripts/uninstall.ps1 removes everything.
;
; The `gitoodo` command (#564): scripts/install.ps1 copies the bundled CLI to $INSTDIR\bin and puts
; only that folder on the user PATH (the install folder also holds uninstall.exe). Every later setup
; refreshes the copy when the folder exists; uninstalling removes it.
!macro NSIS_HOOK_POSTINSTALL
  ${If} ${FileExists} "$INSTDIR\bin\gitoodo.exe"
    CopyFiles /SILENT "$INSTDIR\gitoodo.exe" "$INSTDIR\bin"
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
    ${If} ${FileExists} "$INSTDIR\gitoodo.exe"
      nsExec::Exec '"$INSTDIR\gitoodo.exe" service uninstall classifier'
      Pop $0
    ${EndIf}
    Delete "$INSTDIR\bin\gitoodo.exe"
    RMDir "$INSTDIR\bin"
  ${EndIf}
!macroend
