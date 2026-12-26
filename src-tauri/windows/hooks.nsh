; Before the app's files go: take its hooks out of the AI tools, so they don't call a
; program that no longer exists. Keeps every other setting.
!macro NSIS_HOOK_PREUNINSTALL
  nsExec::Exec '"$INSTDIR\sitegoose-terminal.exe" --unhook'
!macroend
