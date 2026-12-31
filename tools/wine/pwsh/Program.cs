using System;
using System.IO;
using System.Linq;
using System.Text;
using System.Threading;
using System.Management.Automation;
using System.Management.Automation.Runspaces;

// Wine 12에서 배포판 pwsh.exe는 스크립트 출력과 종료 코드를 돌려주지 않는다.
// 같은 엔진을 직접 열어 `pwsh -STA -File <스크립트> [-스위치…]`처럼 실행한다.
static class Program
{
    [STAThread]
    static int Main(string[] args)
    {
        Console.OutputEncoding = new UTF8Encoding(false);
        var state = InitialSessionState.CreateDefault2();
        state.ExecutionPolicy = Microsoft.PowerShell.ExecutionPolicy.Bypass;
        state.ApartmentState = ApartmentState.STA;
        state.ThreadOptions = PSThreadOptions.UseCurrentThread;
        using var runspace = RunspaceFactory.CreateRunspace(state);
        runspace.Open();
        Runspace.DefaultRunspace = runspace;

        using var shell = PowerShell.Create(runspace);
        shell.AddCommand(Path.GetFullPath(args[0]));
        foreach (var name in args.Skip(1)) shell.AddParameter(name.TrimStart('-'));
        shell.AddCommand("Out-String").AddParameter("Stream");
        shell.Streams.Information.DataAdded += (_, e) => Console.WriteLine(shell.Streams.Information[e.Index]);
        shell.Streams.Warning.DataAdded += (_, e) => Console.Error.WriteLine(shell.Streams.Warning[e.Index]);
        shell.Streams.Error.DataAdded += (_, e) => Print(shell.Streams.Error[e.Index]);
        try
        {
            foreach (var line in shell.Invoke()) Console.WriteLine(line);
        }
        catch (RuntimeException e)
        {
            Print(e.ErrorRecord);
            return 1;
        }
        return runspace.SessionStateProxy.GetVariable("LASTEXITCODE") is int code ? code : 0;
    }

    static void Print(ErrorRecord error) =>
        Console.Error.WriteLine($"{error}{error.InvocationInfo?.PositionMessage}\n{error.ScriptStackTrace}");
}
