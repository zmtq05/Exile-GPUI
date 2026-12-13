[CmdletBinding()]
param(
    [ValidateSet('poe1', 'poe2')] [string]$Game = 'poe1',
    [switch]$Rebuild,
    [switch]$NoLaunch,
    [switch]$CreateShortcut,
    [string]$RootDir = (Join-Path $env:LOCALAPPDATA 'Exile-GPUI\dummy-game')
)

$ErrorActionPreference = 'Stop'
$RootDir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($RootDir)
$folder = if ($Game -eq 'poe2') { 'Path of Exile 2' } else { 'Path of Exile' }
$dir = Join-Path $RootDir $folder
$exe = Join-Path $dir 'PathOfExile_x64_KG.exe'
$log = Join-Path $dir 'logs\KakaoClient.txt'

if (-not $NoLaunch) {
    $prefix = $RootDir.TrimEnd('\') + '\'
    foreach ($p in Get-Process -Name PathOfExile_KG,PathOfExile_x64_KG -ErrorAction SilentlyContinue) {
        if (-not $p.Path -or -not $p.Path.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase)) {
            Write-Warning "실제 게임이 실행 중이거나 경로를 확인할 수 없습니다 (PID $($p.Id)). 더미 실행을 중단합니다."
            return
        }
    }
}

# 사용자 지정 경로가 실제 설치 폴더와 겹쳐도 기존 게임을 덮어쓰거나 실행하지 않는다.
$existing = Get-Item -LiteralPath $exe -ErrorAction SilentlyContinue
if ($existing -and $existing.VersionInfo.FileDescription -ne 'Exile-GPUI Dummy Game') {
    throw "더미 게임이 아닌 파일이 있습니다. 다른 -RootDir을 지정하세요. $exe"
}
[IO.Directory]::CreateDirectory((Split-Path -Parent $log)) | Out-Null
if (-not [IO.File]::Exists($log)) {
    [IO.File]::Open($log, [IO.FileMode]::CreateNew).Dispose()
}

if ($Rebuild -or -not $existing -or $existing.LastWriteTimeUtc -lt (Get-Item -LiteralPath $PSCommandPath).LastWriteTimeUtc) {
    $source = @'
using System;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows.Forms;

[assembly: System.Reflection.AssemblyTitle("Exile-GPUI Dummy Game")]

sealed class DummyGame : Form
{
    [DllImport("user32.dll")]
    static extern bool SetProcessDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")]
    static extern bool SetProcessDPIAware();

    static readonly DirectoryInfo Folder = new DirectoryInfo(AppDomain.CurrentDomain.BaseDirectory);
    static readonly string LogFile = Path.Combine(Folder.FullName, "logs", "KakaoClient.txt");
    readonly TextBox input = new TextBox();
    readonly Label status = new Label();
    readonly Button toggle = new Button();
    Rectangle savedBounds;
    FormWindowState savedState;
    int level = 1;

    [STAThread]
    static void Main()
    {
        bool aware = false;
        try { aware = SetProcessDpiAwarenessContext(new IntPtr(-4)); }
        catch (EntryPointNotFoundException) { }
        if (!aware) SetProcessDPIAware();

        // 바탕화면 바로가기는 PowerShell을 거치지 않는다.
        string root = Folder.Parent.FullName.TrimEnd('\\') + "\\";
        foreach (string name in new[] { "PathOfExile_KG", "PathOfExile_x64_KG" })
        foreach (Process process in Process.GetProcessesByName(name))
        {
            try
            {
                if (process.MainModule.FileName.StartsWith(root, StringComparison.OrdinalIgnoreCase))
                    continue;
            }
            catch (InvalidOperationException) { continue; } // 이미 종료됨
            catch (System.ComponentModel.Win32Exception) { }
            MessageBox.Show("실제 게임이 실행 중이거나 경로를 확인할 수 없어 중단합니다.", "Exile-GPUI Dummy Game");
            return;
        }
        Application.EnableVisualStyles();
        Application.Run(new DummyGame());
    }

    DummyGame()
    {
        bool poe2 = Folder.Name == "Path of Exile 2";
        Text = Folder.Name + " (Dummy)";
        BackColor = Color.FromArgb(0x14, 0x16, 0x1A);
        Font = new Font("Malgun Gothic", 10);
        StartPosition = FormStartPosition.CenterScreen;
        ClientSize = new Size(1280, 720);
        MinimumSize = new Size(760, 240);

        var bar = new TableLayoutPanel {
            Dock = DockStyle.Top, AutoSize = true, Padding = new Padding(6),
            ColumnCount = 6, RowCount = 1, BackColor = Color.FromArgb(36, 40, 48)
        };
        for (int i = 0; i < 6; i++)
            bar.ColumnStyles.Add(i == 1 ? new ColumnStyle(SizeType.Percent, 100)
                                        : new ColumnStyle(SizeType.AutoSize));
        toggle.Text = "전체 화면 (F11)";
        toggle.Click += delegate { ToggleScreen(); };
        bar.Controls.Add(toggle);
        input.Anchor = AnchorStyles.Left | AnchorStyles.Right;
        bar.Controls.Add(input);
        bar.Controls.Add(LogButton("1막 진입", delegate {
            if (poe2) EnterArea(1, "G1_1", "강둑");
            else EnterArea(1, "1_1_1", "황혼의 해안");
        }));
        bar.Controls.Add(LogButton("은신처", delegate {
            if (poe2) EnterArea(60, "HideoutCanal", "운하 은신처");
            else EnterArea(60, "HideoutBaths", "호화로운 은신처");
        }));
        bar.Controls.Add(LogButton("맵 진입", delegate {
            if (poe2) EnterArea(80, "MapAugury", "점술");
            else EnterArea(83, "MapWorldsBeach", "해변");
        }));
        bar.Controls.Add(LogButton("레벨 업", delegate {
            level = level == 100 ? 2 : level + 1;
            WriteLog("[INFO Client 1] : TestExile(레인저) 님이 " + level + "레벨이 되었습니다.");
        }));
        foreach (Control c in bar.Controls)
            if (c is Button) {
                c.AutoSize = true;
                c.BackColor = Color.FromArgb(226, 231, 238);
            }
        Controls.Add(bar);
        status.Dock = DockStyle.Bottom;
        status.Height = 36;
        status.TextAlign = ContentAlignment.MiddleLeft;
        status.ForeColor = Color.LightSteelBlue;
        status.Text = "  입력칸에 붙여넣기 • Ctrl+F 검색 • Enter 채팅 • 버튼으로 합성 로그 기록";
        Controls.Add(status);
        Shown += delegate { input.Focus(); };
    }

    Button LogButton(string title, Action action)
    {
        var button = new Button { Text = title };
        button.Click += delegate {
            try { action(); }
            catch (IOException e) { status.Text = e.Message; }
            catch (UnauthorizedAccessException e) { status.Text = e.Message; }
            input.Focus();
        };
        return button;
    }

    void EnterArea(int areaLevel, string id, string name)
    {
        WriteLog("[DEBUG Client 1] Generating level " + areaLevel + " area \"" + id +
                 "\" with seed " + DateTime.UtcNow.Ticks,
                 "[INFO Client 1] : " + name + "에 진입했습니다.");
    }

    void WriteLog(params string[] lines)
    {
        string stamp = DateTime.Now.ToString("yyyy/MM/dd HH:mm:ss", System.Globalization.CultureInfo.InvariantCulture);
        var text = new StringBuilder();
        foreach (string line in lines)
            text.Append(stamp).Append(" 1 00000000 ").AppendLine(line);
        File.AppendAllText(LogFile, text.ToString(), new UTF8Encoding(false));
        status.Text = "  " + stamp + "  " + lines[lines.Length - 1];
    }

    protected override bool ProcessCmdKey(ref Message msg, Keys key)
    {
        if (key == Keys.F11) { ToggleScreen(); return true; }
        if (key == (Keys.Control | Keys.F) || key == Keys.Enter) {
            input.Focus();
            input.SelectAll();
            return true;
        }
        return base.ProcessCmdKey(ref msg, key);
    }

    void ToggleScreen()
    {
        if (FormBorderStyle != FormBorderStyle.None) {
            Rectangle screen = Screen.FromControl(this).Bounds;
            savedState = WindowState;
            savedBounds = savedState == FormWindowState.Normal ? Bounds : RestoreBounds;
            WindowState = FormWindowState.Normal;
            FormBorderStyle = FormBorderStyle.None;
            Bounds = screen;
            toggle.Text = "창 모드 (F11)";
        } else {
            FormBorderStyle = FormBorderStyle.Sizable;
            Bounds = savedBounds;
            WindowState = savedState;
            toggle.Text = "전체 화면 (F11)";
        }
        input.Focus();
    }
}
'@
    $csc = 'C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe'
    $cs = Join-Path $dir ([IO.Path]::GetRandomFileName() + '.cs')
    try {
        [IO.File]::WriteAllText($cs, $source, [Text.UTF8Encoding]::new($true))
        & $csc /nologo /target:winexe /platform:x64 /r:System.Windows.Forms.dll /r:System.Drawing.dll "/out:$exe" $cs
        if ($LASTEXITCODE -ne 0) { throw "더미 게임 컴파일 실패 (코드 $LASTEXITCODE)" }
        Write-Host "컴파일 완료: $exe"
    } finally {
        Remove-Item -LiteralPath $cs -ErrorAction SilentlyContinue
    }
}

if ($CreateShortcut) {
    $suffix = if ($Game -eq 'poe2') { ' (PoE2)' } else { '' }
    $path = Join-Path ([Environment]::GetFolderPath('Desktop')) "Exile-GPUI Dummy Game$suffix.lnk"
    $shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut($path)
    $shortcut.TargetPath = $exe
    $shortcut.Arguments = ''
    $shortcut.WorkingDirectory = $dir
    $shortcut.Save()
    Write-Host "바로가기 생성: $path"
}
if (-not $NoLaunch) {
    Start-Process -FilePath $exe -WorkingDirectory $dir -WindowStyle Normal
}
