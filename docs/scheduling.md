# Daily snapshots

whatgrew never sets up a schedule by itself. The steps below use the scheduler
that your system already has, and each section says how to undo them.

Every schedule runs two commands:

```sh
whatgrew snap PATH --quiet      # store a snapshot, print nothing but errors
whatgrew prune PATH --keep 60   # keep the newest 60 snapshots of this folder
```

`whatgrew PATH` compares with the newest snapshot, which is then never older than
a day. Use `whatgrew PATH --since 7d` to look further back.

Write full paths in a schedule, since it does not know the `PATH` of your shell.

## Windows: Task Scheduler

Create a daily task that runs as your user. Run this in PowerShell, with your
own path to `whatgrew.exe`:

```powershell
$exe     = "C:\Tools\whatgrew.exe"
$folder  = "C:\Projects"
$snap    = New-ScheduledTaskAction -Execute $exe `
             -Argument "snap `"$folder`" --quiet"
$prune   = New-ScheduledTaskAction -Execute $exe `
             -Argument "prune `"$folder`" --keep 60"
$trigger  = New-ScheduledTaskTrigger -Daily -At 12:00
$settings = New-ScheduledTaskSettingsSet -StartWhenAvailable -AllowStartIfOnBatteries
Register-ScheduledTask -TaskName "whatgrew snapshot" `
  -Action $snap, $prune -Trigger $trigger -Settings $settings `
  -Description "Daily whatgrew snapshot of $folder"
```

The task runs `snap` first, then `prune`. It runs while you are signed in, and a
console window may appear for a moment. `-StartWhenAvailable` makes up for a run
that was missed because the computer was off.

To remove the task:

```powershell
Unregister-ScheduledTask -TaskName "whatgrew snapshot" -Confirm:$false
```

Check the task with `Get-ScheduledTask -TaskName "whatgrew snapshot"`, or
run it once now with `Start-ScheduledTask -TaskName "whatgrew snapshot"`.

## Linux: systemd user timer

Use a user timer, so no root access is needed. Create two files in
`~/.config/systemd/user/`.

`whatgrew-snap.service`:

```ini
[Unit]
Description=Take a whatgrew snapshot

[Service]
Type=oneshot
ExecStart=/home/USER/.cargo/bin/whatgrew snap /home/USER/projects --quiet
ExecStartPost=/home/USER/.cargo/bin/whatgrew prune /home/USER/projects --keep 60
```

`ExecStartPost` runs `prune` only if the `ExecStart` line succeeded.

`whatgrew-snap.timer`:

```ini
[Unit]
Description=Daily whatgrew snapshot

[Timer]
OnCalendar=*-*-* 03:00:00
Persistent=true

[Install]
WantedBy=timers.target
```

`Persistent=true` runs a missed snapshot once when the machine starts again.
Enable the timer:

```sh
systemctl --user daemon-reload
systemctl --user enable --now whatgrew-snap.timer
systemctl --user list-timers whatgrew-snap.timer
```

To remove it:

```sh
systemctl --user disable --now whatgrew-snap.timer
rm ~/.config/systemd/user/whatgrew-snap.service ~/.config/systemd/user/whatgrew-snap.timer
systemctl --user daemon-reload
```

## Linux: cron

Edit your own crontab with `crontab -e` and add one line. This runs at 03:00
every day:

```
0 3 * * * /home/USER/.cargo/bin/whatgrew snap /home/USER/projects --quiet && /home/USER/.cargo/bin/whatgrew prune /home/USER/projects --keep 60
```

cron does not use your shell's environment, so write full paths. Set
`WHATGREW_DATA` in the line if you use a custom folder:
`WHATGREW_DATA=/home/USER/.local/share/whatgrew-custom /home/USER/.cargo/bin/whatgrew snap ...`.

To remove the job, run `crontab -e` and delete the line. `crontab -r` removes
your whole crontab, including other jobs, so do not use it unless you have no
other jobs.

## macOS: launchd

Create a LaunchAgent in `~/Library/LaunchAgents/com.example.whatgrew.plist`.
The label must be unique on your Mac. Replace `USER` with your user name.
The job runs `snap` and then `prune` through a shell, so the `&&` works:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>com.example.whatgrew</string>
    <key>ProgramArguments</key>
    <array>
        <string>/bin/sh</string>
        <string>-c</string>
        <string>/Users/USER/.cargo/bin/whatgrew snap /Users/USER/projects --quiet &amp;&amp; /Users/USER/.cargo/bin/whatgrew prune /Users/USER/projects --keep 60</string>
    </array>
    <key>StartCalendarInterval</key>
    <dict>
        <key>Hour</key>
        <integer>3</integer>
        <key>Minute</key>
        <integer>0</integer>
    </dict>
</dict>
</plist>
```

Load it:

```sh
launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/com.example.whatgrew.plist
```

To remove it:

```sh
launchctl bootout gui/$(id -u)/com.example.whatgrew
rm ~/Library/LaunchAgents/com.example.whatgrew.plist
```

macOS may ask once whether whatgrew may read folders such as Documents or Desktop.
Folders it may not read are listed by `whatgrew PATH --skipped`.
