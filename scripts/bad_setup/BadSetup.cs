// Stands in for a setup that goes wrong. Only for the Check workflow.
using System;
using System.IO;
using System.Threading;
using Microsoft.Win32;

class BadSetup {
    static int Main() {
        string place = Environment.GetEnvironmentVariable("BAD_PLACE"), how = Environment.GetEnvironmentVariable("BAD_HOW");
        if (how == "hangs") { Thread.Sleep(600000); return 1; }
        Thread.Sleep(1500);
        File.WriteAllText(place, "half a program");
        if (how == "fails") return 5;
        // It says all went well, but what it put there doesn't start.
        using (var key = Registry.CurrentUser.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Uninstall\NexaShelf", true))
            key.SetValue("DisplayVersion", Environment.GetEnvironmentVariable("BAD_VERSION"));
        return 0;
    }
}
