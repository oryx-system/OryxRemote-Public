# Oryx Remote 안드로이드 서명 키를 만들고 GitHub 비밀값으로 등록한다(처음 한 번만 실행).
# - 키 파일: %USERPROFILE%\.oryx\oryx-android.jks (Windows 업데이트 서명 키와 같은 폴더, 다른 키)
# - 비밀번호는 이 스크립트가 묻는 창에 직접 입력한다. 어디에도 파일로 남기지 않는다.
# - 키 파일과 비밀번호를 잃으면 이미 설치된 앱을 업데이트할 수 없으니 NAS·USB 등 두 곳 이상에 백업한다.
# 키가 이미 있으면 새로 만들지 않고 GitHub 등록만 다시 한다.
$ErrorActionPreference = 'Stop'
$dir = Join-Path $env:USERPROFILE '.oryx'
$jks = Join-Path $dir 'oryx-android.jks'
$alias = 'oryx'
$keytool = 'C:\Android\jdk\bin\keytool.exe'
$repo = 'oryx-system/OryxRemote'

if (Test-Path $jks) {
    Write-Host "키가 이미 있습니다: $jks (새로 만들지 않고 GitHub 등록만 합니다)"
} else {
    New-Item -ItemType Directory -Force $dir | Out-Null
    Write-Host '키 비밀번호를 입력하세요(6자 이상, 두 번). 따로 안전하게 적어 두세요.'
    & $keytool -genkeypair -v -keystore $jks -storetype PKCS12 -alias $alias `
        -keyalg RSA -keysize 4096 -validity 36500 -dname 'CN=Oryx Remote, O=Oryx Datasafe, C=KR'
    if ($LASTEXITCODE -ne 0) { throw 'keytool로 키를 만들지 못했습니다.' }
}

gh secret set ORYX_ANDROID_KEYSTORE_B64 --repo $repo --body ([Convert]::ToBase64String([IO.File]::ReadAllBytes($jks)))
gh secret set ORYX_ANDROID_KEY_ALIAS --repo $repo --body $alias
Write-Host '방금 정한 키 비밀번호를 한 번 더 입력하세요(GitHub 비밀값으로 저장됩니다).'
gh secret set ORYX_ANDROID_KEYSTORE_PASSWORD --repo $repo
if ($LASTEXITCODE -ne 0) { throw '비밀번호 등록에 실패했습니다.' }

Write-Host ''
Write-Host "완료. 지금 바로 이 파일을 NAS·USB에 백업하세요: $jks"
