# Dependencies & API Notes

Every crate dependency and Windows API choice (including deviations from the initial spec) is recorded here with its binary size and RAM impact.

## Crate Dependencies

| Crate | Version | Purpose | Features Enabled | Binary Size Impact | RAM Impact |
| --- | --- | --- | --- | --- | --- |
| `windows` | `0.101.0` | Win32 & WinRT bindings | Phase 0–1 + SMTC + LRCLIB + Metrics/Net + Weather + ScreenTime/AI/Notif/Clip + Ambient/Volume/Speech (`ISpVoice`/`PlaySoundW`) + Dev (`GetExtendedTcpTable`) + Privacy/Startup: `ApplicationModel`, `Foundation`, `Media_Control`, `UI_Notifications`, `UI_Notifications_Management`, `Win32_Devices_FunctionDiscovery`, `Win32_Foundation`, `Win32_Graphics_Direct2D`, `Win32_Graphics_Direct2D_Common`, `Win32_Graphics_Direct3D`, `Win32_Graphics_Direct3D11`, `Win32_Graphics_DirectComposition`, `Win32_Graphics_DirectWrite`, `Win32_Graphics_Dwm`, `Win32_Graphics_Dxgi`, `Win32_Graphics_Dxgi_Common`, `Win32_Graphics_Gdi`, `Win32_Media_Audio`, `Win32_Media_Audio_Endpoints`, `Win32_Media_Speech`, `Win32_NetworkManagement_IpHelper`, `Win32_NetworkManagement_Ndis`, `Win32_Networking_WinHttp`, `Win32_Security`, `Win32_Storage_FileSystem`, `Win32_System_Com`, `Win32_System_Com_StructuredStorage`, `Win32_System_DataExchange`, `Win32_System_Diagnostics_Debug`, `Win32_System_Diagnostics_ToolHelp`, `Win32_System_LibraryLoader`, `Win32_System_Memory`, `Win32_System_Performance`, `Win32_System_Power`, `Win32_System_Registry`, `Win32_System_SystemInformation`, `Win32_System_Threading`, `Win32_System_Variant`, `Win32_System_WinRT`, `Win32_UI_HiDpi`, `Win32_UI_Input_KeyboardAndMouse`, `Win32_UI_Shell`, `Win32_UI_Shell_PropertiesSystem`, `Win32_UI_WindowsAndMessaging` | ~601 KB (pre-sound-pack) | ~29 MB PWS (pre-ambient) |

## Allocator Evaluation

- Pending Phase 2 comparison between default Windows heap and one lightweight alternative.
