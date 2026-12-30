# Backer user guide

## Set up a backup
1. Open Backer and choose **New job**.
2. Pick the folders to back up.
3. Pick the NAS. You can connect directly (SMB, NFS or SFTP; Backer lists the shares it finds) or choose a folder on a
   share your computer has already mounted. Backer puts a small `.backer-destination` marker file there so it can tell
   the share really is connected.
4. Choose a schedule and any exclude patterns (`*.tmp`, `node_modules/`) and review.

Each source folder lands in a folder of the same name under the NAS folder you chose.

## Deleted files
Backer never deletes anything on the NAS by itself. A file you delete on your computer stays on the NAS and is listed
under **Deleted files**. Select files and confirm to remove them from the NAS.

## Restore
Open the job, choose **Browse backup**, tick files or folders and restore them to the original place or another
folder. Backer lists files that already exist and replaces them only if you say so. Restore works after the trial ends.

## Check that your backup is intact
Open the job and use **Backup integrity**. **Check now** reads every file on the NAS back and compares it with the
checksum Backer saved when it copied the file, so damage the NAS never reported (a failing disk, bit rot, a file
cut short or removed) shows up. Every job is checked **every week**, on Sunday at 3 AM, unless you change it under
*Check automatically* (**Every month**, or **Never** to turn it off). Backer sends a notification only when it finds a
problem. **Details** lists the files affected. The result of the last check shows at the top of each job and in the
**Backup health** panel on the Jobs page.

The check only reads. It never copies, repairs or deletes anything on the NAS; you decide what to do with a damaged
copy. It works after the trial ends. A large backup takes a while because every file is read in full, so Backer runs
one check at a time and waits while that job is backing up or restoring. (**Verify backup** is a quicker, different
check: it compares names and sizes with the folders on this computer.)

## Test that a restore works
Once a month (the 1st, at 4 AM) Backer restores a random sample of up to 50 backed-up files from the NAS into a
temporary folder, compares each one with the checksum saved when it was backed up, and deletes the sample. The result,
for example "Restore test passed: 50 of 50 files", shows in the job's **Restore test** card and in the **Backup health**
panel. **Test now** runs one straight away; *Test automatically* changes how often (**Every week**, or **Never**). Backer
sends a notification only when a file does not come back intact. The test only reads the NAS and never touches your
folders; very large files (over 1 GB) are not picked, so a test stays quick.

## Weekly backup report
Every Sunday at 10 AM Backer sends one notification that says where things stand, for example "All 4 jobs protected.
182,410 files. Last checked Sunday. Nothing skipped." A job counts as protected when it is not paused, its last backup
finished, its last check found nothing wrong, and it has backed up within a week (a month for jobs you run by hand, or
your own *alert after* setting). Any job that is not is named in the report. The same report is a card on the Jobs
page and the first line of the menu bar menu, and an AI assistant can ask for it with `backup_health`. Turn the
notification off under **Settings, Weekly report**. Problems are still reported straight away.

## Trial and license
The trial has every feature for 14 days. After that backups stop; history, Verify and restore keep working. Enter your
key under Settings. A key covers every 1.x version.

## If something goes wrong
- **"NAS not reachable"**: check the NAS is on and the share is mounted or the address is right. Backer retries and
  then sends a notification.
- **Nothing runs on schedule**: make sure the Backer service is running (menu bar or system tray icon).
- **Settings, About** shows the app and background agent versions, your license, your system and the data folder.
  If it says the background agent does not match, quit Backer from the menu bar and open it again.
  **Copy details** puts all of it on the clipboard for a support email (only the start and end of your key).
- **Contact support** at info@turtlebox.studio and attach the service log:
  - Mac: `~/Library/Application Support/Backer/agent.log`
  - Windows: `%LOCALAPPDATA%\Backer\agent.log`
  The log holds service events only (start-up, errors), not your file names.

## Known limits
- SFTP key-file login is not available on Windows (password login works).
- On Windows, an AI assistant is approved as one shared "unverified" program, because Windows cannot tell which
  program is on a local port.
