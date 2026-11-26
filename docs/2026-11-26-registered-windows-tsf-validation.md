# Registered Windows TSF validation

This experiment tested whether a registered Windows Text Services Framework (TSF) service can read a focused editor's selection and safely replace it after an explicit Apply. It used fixed synthetic text and replacement commands. The probe recorded outcome codes and left the Synumi runtime and model provider outside the experiment.

## WPF control

A native x64 COM test service was registered with a dedicated class and language profile. A separate, ordinary-permission WPF process found the profile, activated it in that process, and observed the service's activation callback. The probe read the selected synthetic range, kept the original until Apply, rejected a stale Apply after the draft changed, and accepted a fresh Apply. The replacement was read back, and the synthetic prefix and suffix matched their original values. The test used the focused context and compared the selected range and entire synthetic draft before writing inside a TSF edit session. [Microsoft TSF edit sessions](https://learn.microsoft.com/en-us/windows/win32/tsf/edit-sessions)

The process-local registration attempt returned success and failed to activate the service. Administrator approval allowed the regular registration using `ITfInputProcessorProfiles`. [Microsoft text service registration](https://learn.microsoft.com/en-us/windows/win32/tsf/text-service-registration)

## WeChat

In WeChat 4.2.0.53, File Transfer Assistant was focused with the designated synthetic draft selected. The registered service loaded in the live WeChat process and obtained a focused document and top edit context. In three attempts the text returned for the TSF selection failed to match the synthetic draft. The second attempt reselected the input after activation. The third re-entered the same synthetic draft and selected it after activation. The probe stopped before Apply, and the synthetic text stayed unsent.

The test establishes service activation and context discovery in this WeChat version. It leaves the content and kind of the returned range undetermined. Copy suggestion and verified in-place writeback therefore lack a usable capture in this setup. Coexistence with an active Chinese input method was outside this test.

## Cleanup

The input-profile restore calls succeeded, and the WeChat thread's keyboard layout matched its pre-test value. Unregistration removed the temporary COM and TSF keys, and the test profile was absent from the user's input-method list. An independent check found that the service still responded to a read-only context probe inside the original WeChat process after unregistration. A session-level deactivation request returned `0x80004005`, and switching focus away and back did not stop the response. The user exited WeChat from its tray menu, and the restarted WeChat process had no test DLL loaded. All four checked machine and user registration paths were absent after restart. [Microsoft TSF profile deactivation](https://learn.microsoft.com/en-us/windows/win32/api/msctf/nf-msctf-itfinputprocessorprofilemgr-deactivateprofile)

An in-process shutdown command and a check that it stopped responding before unregistration would make later probes easier to clean up.
