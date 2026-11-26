# Registered Windows TSF validation

This experiment tested whether a registered Windows Text Services Framework (TSF) service can read a focused editor's selection and safely replace it after an explicit Apply. It used fixed synthetic text and replacement commands. The probe recorded outcome codes and left the Synumi runtime and model provider outside the experiment.

## WPF control

A native x64 COM test service was registered with a dedicated class and language profile. A separate, ordinary-permission WPF process found the profile, activated it in that process, and observed the service's activation callback. The probe read the selected synthetic range, kept the original until Apply, rejected a stale Apply after the draft changed, and accepted a fresh Apply. The replacement was read back, and the synthetic prefix and suffix matched their original values. The test used the focused context and compared the selected range and entire synthetic draft before writing inside a TSF edit session. [Microsoft TSF edit sessions](https://learn.microsoft.com/en-us/windows/win32/tsf/edit-sessions)

The process-local registration attempt returned success and failed to activate the service. Administrator approval allowed the regular registration using `ITfInputProcessorProfiles`. [Microsoft text service registration](https://learn.microsoft.com/en-us/windows/win32/tsf/text-service-registration)

## WeChat

In WeChat 4.2.0.53, File Transfer Assistant was focused with the designated synthetic draft selected. The registered service loaded in the live WeChat process and obtained a focused document and top edit context. In three attempts the text returned for the TSF selection failed to match the synthetic draft. The second attempt reselected the input after activation. The third re-entered the same synthetic draft and selected it after activation. The probe stopped before Apply, and the synthetic text stayed unsent.

The first run established service activation and context discovery in this WeChat version. It recorded a mismatch and left the content and kind of the returned range undetermined. Copy suggestion and verified in-place writeback lacked a usable capture. Coexistence with an active Chinese input method was outside this test.

## Cleanup

The input-profile restore calls succeeded, and the WeChat thread's keyboard layout matched its pre-test value. Unregistration removed the temporary COM and TSF keys, and the test profile was absent from the user's input-method list. An independent check found that the service still responded to a read-only context probe inside the original WeChat process after unregistration. A session-level deactivation request returned `0x80004005`, and switching focus away and back did not stop the response. The user exited WeChat from its tray menu, and the restarted WeChat process had no test DLL loaded. All four checked machine and user registration paths were absent after restart. [Microsoft TSF profile deactivation](https://learn.microsoft.com/en-us/windows/win32/api/msctf/nf-msctf-itfinputprocessorprofilemgr-deactivateprofile)

An in-process shutdown command and a check that it stopped responding before unregistration would make later probes easier to clean up.

## Read-only follow-up

The registered probe was rerun in WeChat 4.2.0.53 with the same synthetic draft in File Transfer Assistant. It read the selection and the full TSF range in independent calls. The WPF control returned the exact 42 UTF-16 units of selected synthetic text and the expected 58 units of full text, including its prefix and suffix.

| WeChat input state | TSF selection text | Full TSF context text | TSF range collapsed |
| --- | --- | --- | --- |
| Synthetic draft selected with Ctrl+A | `""` (0 UTF-16 units) | `""` (0 UTF-16 units) | Yes |
| Caret moved to the end of the draft | `""` (0 UTF-16 units) | `""` (0 UTF-16 units) | Yes |

In both reads, the context's active view reported the foreground WeChat window, and the base and top of the focused document stack were the same context. Its static status set `TS_SS_TRANSITORY` (`0x00000004`), which indicates a short-lived document. These observations establish that the exposed context contained no text during either test. They do not identify the app's underlying text store or establish what the context contains during input-method composition. [Microsoft TSF status flags](https://learn.microsoft.com/en-us/windows/win32/api/textstor/ns-textstor-ts_status)

The follow-up used read-only TSF sessions and recorded empty values or text matching the synthetic fixture. The controller requested in-process shutdown and successfully deactivated the profile before unregistration. A separate command received no response while the same WeChat window remained foreground. Zero live test timers and zero temporary registration paths remained. The original keyboard layout was restored. Windows retained the stopped test DLL in the running WeChat process pending process exit.
