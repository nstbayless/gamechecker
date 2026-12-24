// mcs Example.cs GameChecker.cs && LD_LIBRARY_PATH=$TARGET mono Example.exe ROM...
using System;
using GameCheckerLib;

class Example
{
    static int Main(string[] args)
    {
        int status = 0;
        using (var gc = new GameChecker())
        {
            Console.WriteLine("gamechecker " + GameChecker.Version);
            foreach (var path in args)
            {
                string json = gc.IdentifyJson(path);
                Console.WriteLine(json.Substring(0, Math.Min(160, json.Length)));
                if (!gc.ArtworkJson(json).Contains("\"boxart\"")) status = 1;
            }
            try { gc.IdentifyJson("/nonexistent/file.gba"); status = 1; }
            catch (GameCheckerException e) { Console.WriteLine("missing file: " + e.Message); }
        }
        Console.WriteLine(GameChecker.SystemIconsJson("snes"));
        try { GameChecker.Update("nope"); status = 1; }
        catch (GameCheckerException e) { Console.WriteLine("bad source: " + e.Message); }
        return status;
    }
}
