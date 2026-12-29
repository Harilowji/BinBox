import type { Terminal } from "@xterm/xterm";

export type CommandBlock = {
  id: string;
  promptLine: number;
  commandLine: number;
  outputStartLine: number;
  endLine?: number;
  exitCode?: number;
  startTime?: number;
  endTime?: number;
  status: "running" | "success" | "error";
  commandText?: string;
};

// xterm giữ 10.000 dòng scrollback; metadata cũ hơn phần đó không còn nội dung để nhảy
// tới hoặc copy nữa. Chặn mảng này tăng vô hạn trong những terminal chạy nhiều ngày.
const MAX_COMMAND_BLOCKS = 512;

export class Osc133Tracker {
  private blocks: CommandBlock[] = [];
  private currentBlock: Partial<CommandBlock> | null = null;
  private seq = 0;
  private term: Terminal;
  private oscDisposable: { dispose(): void } | null = null;
  private disposed = false;
  private onBlocksChange?: (blocks: CommandBlock[]) => void;
  /** Báo lệnh đang chạy (hoặc `null` khi shell rảnh) — thanh tiêu đề dùng để hiện tên app. */
  private onRunningChange?: (cmd: string | null) => void;
  /** Gọi khi shell sẵn sàng nhận lệnh mới (OSC 133;B). */
  private onPromptReady?: () => void;

  constructor(
    term: Terminal,
    onBlocksChange?: (blocks: CommandBlock[]) => void,
    onRunningChange?: (cmd: string | null) => void,
    onPromptReady?: () => void,
  ) {
    this.term = term;
    this.onBlocksChange = onBlocksChange;
    this.onRunningChange = onRunningChange;
    this.onPromptReady = onPromptReady;
    this.register();
  }

  private nextId() {
    return `cmd_${++this.seq}`;
  }

  private register() {
    // Đăng ký OSC 133 handler với parser của xterm.js
    this.oscDisposable = this.term.parser.registerOscHandler(133, (data: string) => {
      if (this.disposed) return true;
      this.handleOsc133(data);
      return true;
    });
  }

  public dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    this.oscDisposable?.dispose();
    this.oscDisposable = null;
    this.onBlocksChange = undefined;
    this.onRunningChange = undefined;
    this.onPromptReady = undefined;
  }

  public handleOsc133(data: string) {
    const parts = data.split(";");
    const action = parts[0]?.trim();
    const currentY = this.term.buffer.active.cursorY + this.term.buffer.active.baseY;

    switch (action) {
      case "A": {
        // Prompt Start
        if (this.currentBlock && this.currentBlock.status === "running") {
          this.currentBlock.endLine = currentY;
          this.currentBlock.endTime = Date.now();
        }

        const id = this.nextId();
        this.currentBlock = {
          id,
          promptLine: currentY,
          commandLine: currentY,
          outputStartLine: currentY,
          status: "running",
          startTime: Date.now(),
        };
        break;
      }

      case "B": {
        // Command Start (Prompt ended)
        if (this.currentBlock) {
          this.currentBlock.commandLine = currentY;
          this.currentBlock.outputStartLine = currentY + 1;
        }
        this.onPromptReady?.();
        break;
      }

      case "C": {
        // Command Executed / Output Start
        if (this.currentBlock) {
          this.currentBlock.outputStartLine = currentY;
          this.currentBlock.startTime = Date.now();
          this.currentBlock.status = "running";

          // Shell gửi kèm dòng lệnh ở dạng `133;C;<lệnh>` (dấu `;` trong lệnh vẫn giữ nguyên).
          // Không có payload thì đọc lại từ buffer — nhưng lúc đó dòng còn dính cả prompt.
          const payload = parts.length > 1 ? parts.slice(1).join(";").trim() : "";
          if (payload) {
            this.currentBlock.commandText = payload;
          } else {
            const line = this.term.buffer.active.getLine(this.currentBlock.commandLine ?? currentY);
            if (line) {
              this.currentBlock.commandText = line.translateToString(true).trim();
            }
          }
          this.onRunningChange?.(this.currentBlock.commandText ?? null);
        }
        break;
      }

      case "D": {
        // Command Finished (D[;exit_code])
        const parsedCode = parts.length > 1 && parts[1] !== "" ? parseInt(parts[1], 10) : 0;
        const normalizedCode = Number.isNaN(parsedCode) ? 0 : parsedCode;
        if (this.currentBlock) {
          this.currentBlock.endLine = currentY;
          this.currentBlock.endTime = Date.now();
          this.currentBlock.exitCode = normalizedCode;
          this.currentBlock.status = normalizedCode === 0 ? "success" : "error";

          const completed = this.currentBlock as CommandBlock;
          this.blocks.push(completed);
          if (this.blocks.length > MAX_COMMAND_BLOCKS) {
            this.blocks.splice(0, this.blocks.length - MAX_COMMAND_BLOCKS);
          }
          this.currentBlock = null;

          this.onRunningChange?.(null);
          if (this.onBlocksChange) {
            this.onBlocksChange([...this.blocks]);
          }
        }
        break;
      }
    }
  }

  public getBlocks(): CommandBlock[] {
    return [...this.blocks];
  }

  public jumpToPreviousCommand(): void {
    const viewY = this.term.buffer.active.viewportY;
    // Tìm block có promptLine < viewportY hiện tại (không dùng cursorY+baseY vốn luôn ở đáy)
    for (let i = this.blocks.length - 1; i >= 0; i--) {
      const b = this.blocks[i];
      if (b.promptLine < viewY) {
        this.term.scrollToLine(b.promptLine);
        return;
      }
    }
    if (this.blocks.length > 0) {
      this.term.scrollToLine(this.blocks[0].promptLine);
    }
  }

  public jumpToNextCommand(): void {
    const viewY = this.term.buffer.active.viewportY;
    // Tìm block có promptLine > viewportY hiện tại
    for (let i = 0; i < this.blocks.length; i++) {
      const b = this.blocks[i];
      if (b.promptLine > viewY) {
        this.term.scrollToLine(b.promptLine);
        return;
      }
    }
    this.term.scrollToBottom();
  }

  public getBlockOutput(block: CommandBlock): string {
    const end = block.endLine ?? this.term.buffer.active.baseY + this.term.buffer.active.cursorY;
    const lines: string[] = [];
    for (let y = block.outputStartLine; y < end; y++) {
      const line = this.term.buffer.active.getLine(y);
      if (line) {
        lines.push(line.translateToString(true));
      }
    }
    return lines.join("\n").trim();
  }

  public getBlockCommand(block: CommandBlock): string {
    if (block.commandText) return block.commandText;
    const line = this.term.buffer.active.getLine(block.commandLine);
    return line ? line.translateToString(true).trim() : "";
  }
}
