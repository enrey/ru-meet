!define RU_MEET_DISPLAY_NAME "Ru-Meet"

!macro RU_MEET_RENAME_SHORTCUT DIR
  ${If} ${FileExists} "${DIR}\${PRODUCTNAME}.lnk"
    Delete "${DIR}\${RU_MEET_DISPLAY_NAME}.lnk"
    Rename "${DIR}\${PRODUCTNAME}.lnk" "${DIR}\${RU_MEET_DISPLAY_NAME}.lnk"
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr SHCTX "${UNINSTKEY}" "DisplayName" "${RU_MEET_DISPLAY_NAME}"
  !insertmacro RU_MEET_RENAME_SHORTCUT "$SMPROGRAMS"
  !insertmacro RU_MEET_RENAME_SHORTCUT "$DESKTOP"
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
    !insertmacro IsShortcutTarget "$SMPROGRAMS\${RU_MEET_DISPLAY_NAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    Pop $0
    ${If} $0 = 1
      !insertmacro UnpinShortcut "$SMPROGRAMS\${RU_MEET_DISPLAY_NAME}.lnk"
      Delete "$SMPROGRAMS\${RU_MEET_DISPLAY_NAME}.lnk"
    ${EndIf}
    !insertmacro IsShortcutTarget "$DESKTOP\${RU_MEET_DISPLAY_NAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    Pop $0
    ${If} $0 = 1
      !insertmacro UnpinShortcut "$DESKTOP\${RU_MEET_DISPLAY_NAME}.lnk"
      Delete "$DESKTOP\${RU_MEET_DISPLAY_NAME}.lnk"
    ${EndIf}
  ${EndIf}
!macroend
