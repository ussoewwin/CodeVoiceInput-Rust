Set fso = CreateObject("Scripting.FileSystemObject")
baseDir = fso.GetParentFolderName(WScript.ScriptFullName)
Set shellApp = CreateObject("Shell.Application")
shellApp.ShellExecute baseDir & "\code-voice-input.exe", "", baseDir, "runas", 1
