import { execFileSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync } from 'node:fs';
const SRC = 'image.png';
const OUT = 'src-tauri/icons/icon.png';
if (!existsSync(SRC)) {
  console.error(`Không tìm thấy ${SRC} - đặt logo vào workspace root rồi chạy lại.`);
  process.exit(1);
}
mkdirSync('src-tauri/icons', { recursive: true });
try {
  execFileSync('convert', [SRC, '-resize', '512x512', OUT], { stdio: 'inherit' });
  console.log('icon written: src-tauri/icons/icon.png (512x512, from image.png)');
} catch {
  copyFileSync(SRC, OUT);
  console.log('icon written: src-tauri/icons/icon.png (copied from image.png)');
}