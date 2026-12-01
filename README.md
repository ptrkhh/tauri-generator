# WebWrap

WebWrap turns a website into its own apps: `<name>-x64.exe` and `<name>-arm64.exe` for Windows, and `<name>.apk` for Android. Each app opens that one site in its own window, with its own sign-ins and storage. Apps are made on your PC by `tauri_generator.exe`. There is no account, no server, and nothing else to install.

## Download

From the [latest release](https://github.com/ptrkhh/tauri-generator/releases/latest):

- `tauri_generator-x64.exe`, for Intel and AMD PCs;
- `tauri_generator-arm64.exe`, for Windows on Arm.

Either one makes all three app files. Neither is code-signed, and neither are the apps it makes, so Windows may show "Windows protected your PC" the first time each one runs: choose **More info**, then **Run anyway**.

## Making an app

1. Run the generator, type a website (HTTPS only), and press **Find**. It fills in the name and icon, and suggests the file types the app should open (**Open with**). Change any of them.
2. Leave **Make the APK** ticked for an Android app too.
3. Press **Generate…** and choose a folder.

Generating the same website into the same folder again updates its apps: an installed Android app updates in place, and its data is kept.

**Back up the Android signing key** (**Back up…** in the generator). The generator makes this key the first time it writes an APK. Without it, a new APK cannot update an app already on a phone, and Android requires uninstalling the old app first.

## Using the apps

- **Windows:** run the exe for your PC. On first launch, an app with file types offers to register them, so files open in it from Explorer.
- **Android:** copy the APK to the phone and open it there. Android asks once to allow installs from that app, and Play Protect may warn about an unknown developer.

## Files

- **Photopea** (`www.photopea.com`) opens `.psd` files from Explorer, or from **Open with** and **Share** on Android. Ctrl+S on Windows, and **File › Save** on both, writes the changes back to the original file. A file Android shares read-only is offered as **Save a copy…**.
- **vscode.dev** opens `.md` files from Explorer and saves them back with Ctrl+S on Windows.
- **Other sites** get an opened file the way they take one in a browser: through their own open dialog or upload box, or a drop. A site that can save to files (the File System Access API, on Windows) saves back; otherwise, saving downloads a copy.
- **Downloads** go to the Downloads folder on Windows. On Android, a download the page makes itself (an export, Save to disk) asks where to save it, and a download from the web opens in the browser.
- Links that open a new window open in your browser.

## Not in this version

- Custom DNS (DNS over HTTPS per app): planned for a later version.
- Code signing.
- Saving back to the original file in vscode.dev on Android.
- macOS, Linux, and the app stores.

## For developers

Everything is built and tested in GitHub Actions (`.github/workflows`). Start with [`HANDOVER.md`](HANDOVER.md), which describes the current state and points to the designs, plans, and evidence under [`docs/`](docs/).
