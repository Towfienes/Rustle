# Research notes: v0.2

## R1 Browser tab sleep by policy (verified 2026-12-05 on the reference PC, not domain-joined)
Opened chrome://policy in the installed Google Chrome:
- `HighEfficiencyModeEnabled` = true (HKLM, Machine): status **OK, Superseding**.
- `MemorySaverModeSavings` = 2 (HKCU, Current user): status **OK**. HKCU needs no admin.
- `StartupBoostEnabled` (HKLM): **Error**; it is an Edge policy, Chrome rejects it.
Decision: tab sleep writes `HighEfficiencyModeEnabled=1` and `MemorySaverModeSavings` under
`HKCU\SOFTWARE\Policies\Google\Chrome` (Brave: `BraveSoftware\Brave`), Edge gets
`SleepingTabsEnabled=1` under `HKCU\SOFTWARE\Policies\Microsoft\Edge`. Previous values are recorded
first and put back on turn-off. Chrome shows "Managed by your organization" while a policy is set.
Fallback (FR-011) stays for browsers that report the policy as ignored.
