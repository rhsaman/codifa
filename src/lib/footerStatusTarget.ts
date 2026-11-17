import type { ChatMessage } from '../types'

/** پیامی که وضعیت فوتر چت (پروگرس کامپکت، خطا، نوتیس) روی آن سوار می‌شود.
 *
 *  فوتر فقط برای پیام‌های غیرکاربر رندر می‌شود، پس اگر آخرین پیام قابل‌نمایش
 *  پیام کاربر باشد، وضعیت اصلاً دیده نمی‌شد (باگ «گاهی پروگرس کامپکت نیست»).
 *  برای وضعیت کامپکت: آخرین پیام غیرکاربر انتخاب می‌شود؛ و چون کامپکت کل ترن را
 *  بلاک می‌کند، حتی اگر همان پیام خطا/وقفه/ریترای خودش را دارد پروگرس جلو می‌افتد
 *  (ChatMessageView هم همین اولویت را رعایت می‌کند).
 *  برای بقیهٔ وضعیت‌ها رفتار قبلی حفظ می‌شود: فقط آخرین پیام، و فقط اگر
 *  نوتیس مخصوص خودش را نداشته باشد. */
export function footerStatusTargetId(
  visible: ChatMessage[],
  kind: 'compact' | 'info' | 'error',
): string | null {
  if (visible.length === 0) return null
  if (kind === 'compact') {
    for (let i = visible.length - 1; i >= 0; i--) {
      if (visible[i].role !== 'user') return visible[i].id
    }
    return null
  }
  const last = visible[visible.length - 1]
  if (last.retry || last.error || last.interrupted) return null
  return last.id
}
