# Windows code signing (Azure Artifact Signing)

The release workflow signs the Windows app executable, the bundled `backer-agent.exe` and the MSI with Azure
Artifact Signing (Microsoft's new name for Trusted Signing). It is **off** until you switch it on, so unsigned builds
keep working.

How it works: the `windows` job installs [`artifact-signing-cli`](https://github.com/Levminer/trusted-signing-cli)
and hands it to Tauri as `bundle.windows.signCommand`. Tauri signs each program before packing it, then signs the MSI,
then makes the updater `.msi.sig` over the signed MSI, so auto-updates keep verifying. A "Check the Windows
signatures" step unpacks the MSI and fails the build if any file is not validly signed while signing is on.

## Turn it on

1. In Azure you need an Artifact Signing account, a completed identity validation, and a **Public Trust** certificate
   profile. Note:
   - the **account name** and **certificate profile name**;
   - the **endpoint** for the account's region (account Overview, "Account URI"), e.g. `https://eus.codesigning.azure.net`.
     A region/endpoint mismatch gives 403 errors.
2. Microsoft Entra ID, App registrations, New registration (single tenant, no redirect URI). From its Overview copy the
   **Directory (tenant) ID** and **Application (client) ID**. Under Certificates & secrets, make a client secret and
   copy its **Value** (shown once). Note the expiry date; signing stops when it expires.
3. On the Artifact Signing **account**: Access control (IAM), Add role assignment, role
   **Artifact Signing Certificate Profile Signer**, members: the app registration from step 2.
4. GitHub repository, Settings, Secrets and variables, Actions:
   - Secrets: `AZURE_TENANT_ID`, `AZURE_CLIENT_ID`, `AZURE_CLIENT_SECRET`
   - Variables: `AZURE_SIGNING_ENDPOINT`, `AZURE_SIGNING_ACCOUNT`, `AZURE_SIGNING_PROFILE`
   - Variable `WINDOWS_SIGNING` = `true` (this is the switch)
5. Test without releasing: Actions, ci, Run workflow on `main` with `release_tag` empty. The `windows` job's
   "Check the Windows signatures" step should list the MSI, the app executable and `backer-agent.exe` as `Valid`.
6. Cut a release as usual. Check the downloaded MSI: right-click, Properties, Digital Signatures.
7. Then update the Windows notes in the README and on turtlebox.studio (the SmartScreen warning text), and remove the
   "not code-signed" line from `docs/updates.md`.

SmartScreen reputation for Artifact Signing certificates builds up quickly, but the first downloads may still warn.
To switch signing off again set `WINDOWS_SIGNING` to anything other than `true`.
