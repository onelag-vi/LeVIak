# The first settings.ini of a player: default-settings.ini, with what his card's memory and his screen ask for. Only read by PLAY_AMD.ps1, and
# only where there is no settings.ini yet. Whatever cannot be found out leaves default-settings.ini as it is.
# FSR and XeSS 2x stay as they are for every card. None of the lower values has been measured on such a card yet.
Set-StrictMode -Version Latest

# A tier by the card's own memory in MiB (0: unknown). The driver keeps a little of it, so 16 GB are some 16,190 MiB.
function Get-CardTier([long]$MiB) {
    if ($MiB -le 0) { return 'unknown' }
    if ($MiB -lt 9728) { return '8' }
    if ($MiB -lt 14848) { return '12' }
    '16'
}

# What a tier has other than default-settings.ini ('16' and 'unknown': nothing).
function Get-TierValues([string]$Tier) {
    switch ($Tier) {
        '8' { [ordered]@{ upscaler_mode = 'balanced'; rt_preset = 'lite'; texture_distance_all = '1' } }
        '12' { [ordered]@{ upscaler_mode = 'quality'; texture_distance_all = '1' } }
        default { [ordered]@{} }
    }
}

# The picture for a screen: its own size where the engine offers it, else the largest one offered that fits and has its shape. Never more than 1440
# lines, which is what every card had until now: a 4K screen gets 2560x1440, and the player can choose more with F10. '' : leave it.
function Get-FirstResolution([int]$Width, [int]$Height) {
    $offered = '3840x1600', '3440x1440', '2560x1600', '2560x1440', '2560x1080', '1920x1200', '1920x1080', '1680x1050', '1280x800', '1280x720'
    if ($Width -lt 1280 -or $Height -lt 720) { return '' }
    # (Wide screens of 1080 and 1200 lines: at 2560x1440 the engine would fill them with a picture of 5120x1440, or leave bars at the sides.)
    if ("${Width}x$Height" -in $offered + '3840x1200', '3840x1080') { return "${Width}x$Height" }
    $shape = $Width / $Height
    foreach ($size in $offered) {
        [int]$w, [int]$h = $size -split 'x'
        if ($h -le 1440 -and $w -le $Width -and $h -le $Height -and [math]::Abs($w / $h / $shape - 1) -lt 0.03) { return $size }
    }
    ''
}

# Puts values into the text of a settings.ini: in the line of their key, or as a new line at the end of [picture].
function Set-IniValues([string]$Text, [Collections.IDictionary]$Values) {
    $lines = [Collections.Generic.List[string]]($Text.TrimEnd() -split '\r?\n')
    foreach ($key in $Values.Keys) {
        $line = "$key = $($Values[$key])"
        $at = $lines.FindIndex([Predicate[string]] { param($l) $l -match "^\s*$([regex]::Escape($key))\s*=" })
        if ($at -ge 0) { $lines[$at] = $line; continue }
        $from = $lines.FindIndex([Predicate[string]] { param($l) $l.Trim() -eq '[picture]' })
        if ($from -lt 0) { $lines.Insert(0, '[picture]'); $from = 0 }
        $to = $from + 1
        while ($to -lt $lines.Count -and -not $lines[$to].TrimStart().StartsWith('[')) { $to++ }
        $lines.Insert($to, $line)
    }
    ($lines -join "`r`n") + "`r`n"
}

# The text of the first settings.ini.
function Get-FirstSettings([string]$Default, [long]$MiB, [int]$Width, [int]$Height) {
    $values = Get-TierValues (Get-CardTier $MiB)
    $size = Get-FirstResolution $Width $Height
    if ($size) { $values['resolution'] = $size }
    if ($values.Count -eq 0) { return $Default }
    Set-IniValues $Default $values
}

# The most memory of its own a Radeon in this PC has, in MiB (0: not found out). Win32_VideoController's AdapterRAM ends at 4 GB: the driver's own
# number stands in the registry, under the key the device names, so cards that were taken out do not count.
function Get-RadeonMiB {
    $most = 0L
    try {
        foreach ($card in Get-CimInstance Win32_VideoController -ErrorAction Stop | Where-Object { "$($_.PNPDeviceID)" -like 'PCI\VEN_1002*' }) {
            try {
                $driver = (Get-ItemProperty -LiteralPath "HKLM:\SYSTEM\CurrentControlSet\Enum\$($card.PNPDeviceID)" -Name Driver -ErrorAction Stop).Driver
                $name = 'HardwareInformation.qwMemorySize'
                $bytes = (Get-ItemProperty -LiteralPath "HKLM:\SYSTEM\CurrentControlSet\Control\Class\$driver" -Name $name -ErrorAction Stop).$name
                if ($bytes -is [byte[]]) { $bytes = [BitConverter]::ToInt64($bytes, 0) }
                $most = [math]::Max($most, [long]($bytes / 1MB))
            } catch { continue }
        }
    } catch { return 0L }
    $most
}

# The main screen's size in its own pixels, whatever Windows' scaling is (0, 0: not found out).
function Get-MainScreen {
    try {
        if (-not ('LeviakFirst.Screen' -as [type])) {
            Add-Type -Namespace LeviakFirst -Name Screen -MemberDefinition @"
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern System.IntPtr GetDC(System.IntPtr window);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern int ReleaseDC(System.IntPtr window, System.IntPtr dc);
[System.Runtime.InteropServices.DllImport("gdi32.dll")] public static extern int GetDeviceCaps(System.IntPtr dc, int what);
"@
        }
        $dc = [LeviakFirst.Screen]::GetDC([IntPtr]::Zero)
        if ($dc -eq [IntPtr]::Zero) { return 0, 0 }
        # DESKTOPHORZRES and DESKTOPVERTRES.
        try { return [LeviakFirst.Screen]::GetDeviceCaps($dc, 118), [LeviakFirst.Screen]::GetDeviceCaps($dc, 117) }
        finally { [void][LeviakFirst.Screen]::ReleaseDC([IntPtr]::Zero, $dc) }
    } catch { return 0, 0 }
}

# For a player who has a settings.ini: the values this card's tier would start with and he has otherwise ('' : none). Nothing is changed.
function Get-TierNote([string]$Text, [long]$MiB) {
    $values = Get-TierValues (Get-CardTier $MiB)
    $other = foreach ($key in $values.Keys) {
        if ($Text -notmatch "(?m)^\s*$([regex]::Escape($key))\s*=\s*$([regex]::Escape($values[$key]))\s*$") { "$key = $($values[$key])" }
    }
    @($other) -join ', '
}