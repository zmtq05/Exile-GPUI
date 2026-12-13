[CmdletBinding()]
param(
    [ValidateSet('poe1', 'poe2')] [string]$Game = 'poe1',
    [switch]$Rebuild,
    [switch]$NoLaunch,
    [switch]$CreateShortcut,
    [string]$Scenario,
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
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Globalization;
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
    readonly Button next = new Button();
    readonly Button auto = new Button();
    readonly ComboBox speed = new ComboBox();
    readonly Timer timer = new Timer();
    // 재생 단계는 지역 생성 줄에서 나뉜다. 본문은 원래 시각을 뺀 나머지다.
    readonly List<List<string>> steps = new List<List<string>>();
    readonly List<DateTime> stepTimes = new List<DateTime>();
    readonly List<string> stepAreas = new List<string>();
    int position;
    bool playing;
    Rectangle savedBounds;
    FormWindowState savedState;
    int level = 1;

    [STAThread]
    static void Main(string[] args)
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
        Application.Run(new DummyGame(args.Length > 0 ? args[0] : null));
    }

    DummyGame(string scenario)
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
        var replayBar = new FlowLayoutPanel {
            Dock = DockStyle.Top, AutoSize = true, Padding = new Padding(6, 0, 6, 6),
            BackColor = Color.FromArgb(36, 40, 48), WrapContents = false
        };
        replayBar.Controls.Add(ReplayButton(new Button(), "재생 파일…", OpenReplay));
        replayBar.Controls.Add(ReplayButton(next, "다음 (F8)", NextStep));
        replayBar.Controls.Add(ReplayButton(auto, "자동 재생", ToggleAuto));
        speed.DropDownStyle = ComboBoxStyle.DropDownList;
        speed.Items.AddRange(new object[] { "1배속", "4배속", "16배속" });
        speed.SelectedIndex = 1;
        speed.Width = 90;
        speed.Margin = new Padding(3, 4, 3, 3);
        replayBar.Controls.Add(speed);
        next.Enabled = auto.Enabled = false;
        timer.Tick += delegate {
            timer.Stop();
            if (playing && WriteStep()) ScheduleStep();
        };
        Controls.Add(replayBar); // 먼저 넣은 쪽이 아래에 붙는다.
        Controls.Add(bar);
        status.Dock = DockStyle.Bottom;
        status.Height = 36;
        status.TextAlign = ContentAlignment.MiddleLeft;
        status.ForeColor = Color.LightSteelBlue;
        status.Text = "  입력칸에 붙여넣기 • Ctrl+F 검색 • Enter 채팅 • 버튼으로 합성 로그 기록";
        Controls.Add(status);
        Shown += delegate {
            if (scenario != null) {
                try { LoadReplay(scenario); }
                catch (IOException e) { status.Text = "  " + e.Message; }
                catch (UnauthorizedAccessException e) { status.Text = "  " + e.Message; }
            }
            input.Focus();
        };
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

    Button ReplayButton(Button button, string title, Action action)
    {
        button.Text = title;
        button.AutoSize = true;
        button.BackColor = Color.FromArgb(226, 231, 238);
        button.Click += delegate { action(); input.Focus(); };
        return button;
    }
    void OpenReplay()
    {
        using (var dialog = new OpenFileDialog {
            Title = "재생할 로그 시나리오",
            Filter = "텍스트 (*.txt)|*.txt|모든 파일 (*.*)|*.*"
        })
        {
            if (dialog.ShowDialog(this) != DialogResult.OK) return;
            try { LoadReplay(dialog.FileName); }
            catch (IOException e) { status.Text = "  " + e.Message; }
            catch (UnauthorizedAccessException e) { status.Text = "  " + e.Message; }
        }
    }
    // 줄 형식은 KakaoClient.txt와 같다. 빈 줄과 '#' 줄은 건너뛴다. 시각이 없는 줄은 앞 줄 시각을 쓴다.
    void LoadReplay(string file)
    {
        StopAuto();
        steps.Clear();
        stepTimes.Clear();
        stepAreas.Clear();
        DateTime last = DateTime.MinValue;
        foreach (string line in File.ReadAllLines(file, Encoding.UTF8))
        {
            if (line.Trim().Length == 0 || line.StartsWith("#")) continue;
            DateTime time;
            string body;
            if (line.Length > 19 && line[19] == ' ' && DateTime.TryParseExact(line.Substring(0, 19),
                    "yyyy/MM/dd HH:mm:ss", CultureInfo.InvariantCulture, DateTimeStyles.None, out time))
            {
                body = line.Substring(19);
                last = time;
            }
            else
            {
                time = last;
                body = " 1 00000000 " + line;
            }
            int marker = body.IndexOf("] Generating level ", StringComparison.Ordinal);
            if (marker >= 0 || steps.Count == 0)
            {
                steps.Add(new List<string>());
                stepTimes.Add(time);
                string area = "";
                int open = marker < 0 ? -1 : body.IndexOf('"', marker);
                int close = open < 0 ? -1 : body.IndexOf('"', open + 1);
                if (close > open) area = body.Substring(open + 1, close - open - 1);
                stepAreas.Add(area);
            }
            steps[steps.Count - 1].Add(body);
        }
        position = 0;
        next.Enabled = auto.Enabled = steps.Count > 0;
        status.Text = "  " + Path.GetFileName(file) + " " + steps.Count +
                      "단계 • 오버레이가 뜬 뒤 다음(F8) 또는 자동 재생 (연결 전에 쓴 줄은 앱이 읽지 않음)";
    }
    void NextStep()
    {
        StopAuto();
        WriteStep();
    }
    void ToggleAuto()
    {
        if (playing) { StopAuto(); return; }
        playing = true;
        auto.Text = "정지";
        if (WriteStep()) ScheduleStep();
    }
    void StopAuto()
    {
        playing = false;
        timer.Stop();
        auto.Text = "자동 재생";
    }
    // 원래 간격을 배속으로 나누고 0.3~3초로 자른다. 오래 쉰 구간에서도 멈추지 않는다.
    void ScheduleStep()
    {
        if (position >= steps.Count) { StopAuto(); return; }
        double ms = 1000;
        DateTime from = stepTimes[position - 1], to = stepTimes[position];
        if (from != DateTime.MinValue && to != DateTime.MinValue)
            ms = (to - from).TotalMilliseconds / (new[] { 1, 4, 16 })[speed.SelectedIndex];
        timer.Interval = (int)Math.Max(300, Math.Min(3000, ms));
        timer.Start();
    }
    bool WriteStep()
    {
        if (position >= steps.Count)
        {
            StopAuto();
            status.Text = "  재생 끝 (" + steps.Count + "단계)";
            return false;
        }
        try
        {
            AppendLog(steps[position]);
        }
        catch (IOException e) { StopAuto(); status.Text = "  " + e.Message; return false; }
        catch (UnauthorizedAccessException e) { StopAuto(); status.Text = "  " + e.Message; return false; }
        position++;
        string area = stepAreas[position - 1];
        status.Text = "  재생 " + position + "/" + steps.Count + (area.Length > 0 ? " • " + area : "");
        return true;
    }
    void AppendLog(List<string> bodies)
    {
        string stamp = DateTime.Now.ToString("yyyy/MM/dd HH:mm:ss", CultureInfo.InvariantCulture);
        var text = new StringBuilder();
        foreach (string body in bodies)
            text.Append(stamp).AppendLine(body);
        File.AppendAllText(LogFile, text.ToString(), new UTF8Encoding(false));
    }
    void EnterArea(int areaLevel, string id, string name)
    {
        WriteLog("[DEBUG Client 1] Generating level " + areaLevel + " area \"" + id +
                 "\" with seed " + DateTime.UtcNow.Ticks,
                 "[INFO Client 1] : " + name + "에 진입했습니다.");
    }

    void WriteLog(params string[] lines)
    {
        var bodies = new List<string>();
        foreach (string line in lines)
            bodies.Add(" 1 00000000 " + line);
        AppendLog(bodies);
        status.Text = "  " + lines[lines.Length - 1];
    }

    protected override bool ProcessCmdKey(ref Message msg, Keys key)
    {
        if (key == Keys.F11) { ToggleScreen(); return true; }
        if (key == Keys.F8) {
            if (next.Enabled) NextStep();
            return true;
        }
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
    if ($Scenario) {
        $Scenario = (Resolve-Path -LiteralPath $Scenario).ProviderPath
        Start-Process -FilePath $exe -WorkingDirectory $dir -WindowStyle Normal -ArgumentList "`"$Scenario`""
    } else {
        Start-Process -FilePath $exe -WorkingDirectory $dir -WindowStyle Normal
    }
}
