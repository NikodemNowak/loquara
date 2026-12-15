; Libraries of the ONNX Runtime engine that versions before 0.13 installed
; beside loquara.exe. The current engine does not load them; an upgrade
; installs over the old folder, so they are removed here (about 32 MB).
!macro NSIS_HOOK_POSTINSTALL
  Delete "$INSTDIR\onnxruntime.dll"
  Delete "$INSTDIR\onnxruntime_providers_shared.dll"
  Delete "$INSTDIR\sherpa-onnx-c-api.dll"
  Delete "$INSTDIR\sherpa-onnx-cxx-api.dll"
  Delete "$INSTDIR\DirectML.dll"
!macroend
