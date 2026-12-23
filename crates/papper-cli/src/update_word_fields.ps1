# Update fields and directories in a Papper-owned temporary DOCX copy via Microsoft Word.
# Rust writes a UTF-8 JSON request and invokes this script with Windows PowerShell
# (-NoProfile -ExecutionPolicy Bypass -File), never interpolating COM commands into a shell.
# Opens an invisible copy with automatic on-open prompts disabled, updates TOC/TOF/body/story
# fields until pagination stabilizes, saves and closes only that copy. User documents and
# global Word options remain intact; Application.Quit is never called.
param([string]$RequestPath)

$ErrorActionPreference = 'Stop'
$request = Get-Content -LiteralPath $RequestPath -Raw -Encoding UTF8 | ConvertFrom-Json
$application = $null
$document = $null
$documents = $null

function Get-WordApplication {
    # Prefer ROT attachment; an existing but inaccessible Word must not start a second instance.
    try {
        return [Runtime.InteropServices.Marshal]::GetActiveObject('Word.Application')
    } catch {
        if (Get-Process -Name WINWORD -ErrorAction SilentlyContinue) {
            throw 'Cannot attach to running Microsoft Word via COM; ensure Papper and Word run at the same privilege level'
        }
        try {
            $ownedApplication = New-Object -ComObject Word.Application
        } catch {
            throw 'Microsoft Word is not available for --update-fields; install desktop Word on Windows'
        }
        $ownedApplication.Visible = $false
        return $ownedApplication
    }
}

function Prepare-OwnedCopy {
    # Disable dirty flags and updateFields before opening so Word neither prompts
    # nor runs premature field updates before pagination completes.
    param([string]$Source, [string]$Destination)
    Copy-Item -LiteralPath $Source -Destination $Destination -Force
    Add-Type -AssemblyName System.IO.Compression
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [IO.Compression.ZipFile]::Open($Destination, [IO.Compression.ZipArchiveMode]::Update)
    try {
        foreach ($entry in @($archive.Entries)) {
            if ($entry.FullName -notmatch '^word/.*\.xml$') { continue }
            $stream = $entry.Open()
            try {
                $xml = New-Object Xml.XmlDocument
                $xml.PreserveWhitespace = $true
                $xml.Load($stream)
            } finally { $stream.Dispose() }
            $namespace = 'http://schemas.openxmlformats.org/wordprocessingml/2006/main'
            $namespaces = New-Object Xml.XmlNamespaceManager($xml.NameTable)
            $namespaces.AddNamespace('w', $namespace)
            $changed = $false
            if ($entry.FullName -eq 'word/settings.xml') {
                $setting = $xml.SelectSingleNode('/w:settings/w:updateFields', $namespaces)
                if ($null -eq $setting) {
                    $setting = $xml.CreateElement('w', 'updateFields', $namespace)
                    [void]$xml.DocumentElement.AppendChild($setting)
                }
                [void]$setting.SetAttribute('val', $namespace, 'false')
                $changed = $true
            }
            foreach ($field in $xml.SelectNodes('//w:fldChar[@w:dirty] | //w:fldSimple[@w:dirty]', $namespaces)) {
                [void]$field.SetAttribute('dirty', $namespace, 'false')
                $changed = $true
            }
            if ($changed) {
                $stream = $entry.Open()
                try {
                    $stream.SetLength(0)
                    $xml.Save($stream)
                } finally { $stream.Dispose() }
            }
        }
    } finally { $archive.Dispose() }
}

function Update-DocumentFields {
    # Directory expansion can shift later pages; repeat until pagination and results stabilize.
    param($Document)
    $previous = $null
    $passes = 0
    for ($attempt = 0; $attempt -lt 6; $attempt++) {
        $passes = $attempt + 1
        $Document.Repaginate()
        foreach ($toc in $Document.TablesOfContents) { $toc.Update() }
        foreach ($tof in $Document.TablesOfFigures) { $tof.Update() }
        [void]$Document.Fields.Update()
        foreach ($section in $Document.Sections) {
            foreach ($story in @($section.Headers, $section.Footers)) {
                foreach ($variant in $story) {
                    if ($variant.Exists) { [void]$variant.Range.Fields.Update() }
                }
            }
        }
        $Document.Repaginate()
        $pages = [int]$Document.ComputeStatistics(2)
        $tocText = @($Document.TablesOfContents | ForEach-Object { [string]$_.Range.Text }) -join '|'
        $tofText = @($Document.TablesOfFigures | ForEach-Object { [string]$_.Range.Text }) -join '|'
        $pageRefs = @($Document.Fields | Where-Object {
            $code = $_.Code.Text.Trim()
            $code.StartsWith('PAGEREF ') -or $code.StartsWith('TOC ')
        } | ForEach-Object { [string]$_.Result.Text }) -join '|'
        $state = "$pages|$tocText|$tofText|$pageRefs"
        if ($state -eq $previous) {
            return @{ passes = $passes; pages = $pages; stabilized = $true }
        }
        $previous = $state
    }
    $pages = [int]$Document.ComputeStatistics(2)
    return @{ passes = $passes; pages = $pages; stabilized = $false }
}

$owned = [IO.Path]::GetFullPath([string]$request.owned)
try {
    Prepare-OwnedCopy ([IO.Path]::GetFullPath([string]$request.source)) $owned
    $application = Get-WordApplication
    $documents = $application.Documents
    # Open(FileName, ConfirmConversions, ReadOnly=false, AddToRecentFiles=false, ..., Visible=false)
    $document = $documents.Open($owned, $false, $false, $false,
        '', '', $false, '', '', 0, 50001, $false)
    $stats = Update-DocumentFields $document
    $document.Save()
    $document.Close(0)
    [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($document)
    $document = $null

    $result = [ordered]@{
        passes = $stats.passes
        pages = $stats.pages
        stabilized = $stats.stabilized
    }
    $result | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $request.result -Encoding UTF8
} finally {
    if ($null -ne $document) {
        $document.Close(0)
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($document)
    }
    if ($null -ne $documents) { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($documents) }
    if ($null -ne $application) { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($application) }
}
