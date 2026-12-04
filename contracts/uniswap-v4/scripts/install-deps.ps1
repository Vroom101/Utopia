$ErrorActionPreference = 'Stop'
$env:PATH = "$(Join-Path ~ '.foundry/bin')$([IO.Path]::PathSeparator)$env:PATH"
$dependencies = @(
    'Uniswap/v4-core@rev=d153b048868a60c2403a3ef5b2301bb247884d46'
    'Uniswap/v4-periphery@rev=7ebd04b161745b75ed0c24ba2df3bc7c25f65606'
    'OpenZeppelin/uniswap-hooks@rev=bd5287c4a9f5c22c2393f7587a9b357662916115'
    'OpenZeppelin/openzeppelin-contracts@rev=fcbae5394ae8ad52d8e580a3477db99814b9d565'
    'transmissions11/solmate@rev=4b47a19038b798b4a33d9749d25e570443520647'
)

Push-Location $PSScriptRoot/..
try {
    foreach ($dependency in $dependencies) {
        forge install --no-git $dependency
        if ($LASTEXITCODE -ne 0) { throw "Forge failed to install $dependency" }
    }
} finally {
    Pop-Location
}
