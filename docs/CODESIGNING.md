# Trusted Windows Code Signing for Koko

Windows 11 **Smart App Control** (and Microsoft Store Win32 WinGet packages) blocks any `.exe` that is unsigned or signed with a self-signed certificate.

Koko's build & release workflow ([`.github/workflows/release.yml`](../.github/workflows/release.yml)) automatically signs **both** the embedded `koko-app.exe` runtime and the outer `koko.exe` installer using whichever trusted CA option you configure below.

---

## Option A: SignPath Foundation (Free for Open Source, Recommended globally)

SignPath issues free, trusted Authenticode certificates to qualifying open-source projects worldwide (including India) without hardware USB tokens.

1. Apply for open-source signing at <https://about.signpath.io/product/open-source> for `https://github.com/Ankit-Mahadani/koko`.
2. In your SignPath dashboard, generate a **CI User API Token** and note your **Organization ID**, **Project Slug**, and **Signing Policy Slug** (usually `release-signing`).
3. In GitHub → **Settings → Secrets and variables → Actions**:
   - **Secret**: `SIGNPATH_API_TOKEN`
   - **Variables**:
     - `SIGNPATH_ORG_ID` *(your SignPath Organization GUID)*
     - `SIGNPATH_PROJECT_SLUG` *(your SignPath Project Slug)*
     - `SIGNPATH_POLICY_SLUG` *(optional — defaults to `release-signing`)*

---

## Option B: Microsoft Azure Artifact Signing (US / Canada Individuals & Supported Org Regions)

Azure Artifact Signing issues short-lived certificates chaining directly to the **Microsoft Trusted Root Program**, which clears **Smart App Control** immediately without waiting weeks to build SmartScreen reputation.

1. In Azure Portal, create an **Artifact Signing Account** and complete **Identity Validation** for `Ankit Mahadani` (Individual or Organization), then create a **Public Trust** **Certificate Profile**.
2. Create a Microsoft Entra App Registration with a Federated Credential (OIDC) for your GitHub repo (`Ankit-Mahadani/koko`, branch `main`), and grant that service principal the **Artifact Signing Certificate Profile Signer** role on the Certificate Profile.
3. Add these in GitHub -> **Settings -> Secrets and variables -> Actions**:
   - **Variables**:
     - `AZURE_SIGNING_ENDPOINT` (e.g. `https://eus.codesigning.azure.net/`)
     - `AZURE_SIGNING_ACCOUNT` (your Artifact Signing account name)
     - `AZURE_SIGNING_PROFILE` (your Certificate Profile name)
   - **Secrets**:
     - `AZURE_CLIENT_ID`
     - `AZURE_TENANT_ID`
     - `AZURE_SUBSCRIPTION_ID`

Every push to `main` will now automatically sign both `koko-app.exe` and `koko.exe` with your Microsoft-trusted publisher identity and timestamp via `http://timestamp.acs.microsoft.com`.

---

## Option C: Commercial OV / EV Code-Signing `.pfx` Certificate

If you purchase an Authenticode `.pfx` certificate (Sectigo, DigiCert, SSL.com, etc.):

1. Encode your `.pfx` file cleanly on PowerShell:
   ```powershell
   [Convert]::ToBase64String([IO.File]::ReadAllBytes("C:\path\to\codesign.pfx")) | Set-Clipboard
   ```
2. Add these GitHub **Actions Secrets**:
   - `CODESIGN_PFX_BASE64`: the Base64 string from step 1
   - `CODESIGN_PFX_PASSWORD`: the `.pfx` password

`tools/sign-exe.ps1` automatically embeds the full certificate chain and RFC 3161 SHA-256 timestamp (`signtool.exe` when available, or PowerShell `Set-AuthenticodeSignature -IncludeChain All`), and CI verifies `Get-AuthenticodeSignature` status equals `Valid`.

---

## Local Testing (`sign-exe.ps1`)

```powershell
# Verify signing script against a commercial PFX locally:
.\tools\build-exe.ps1
.\tools\sign-exe.ps1 -ExePath target\release\koko.exe -PfxPath C:\path\to\cert.pfx -PfxPassword "..." -RequireTrusted
```
