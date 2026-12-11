import { CircleCheck, CircleX, Info, TriangleAlert } from "lucide-react";

const markers = {
  ok: { Icon: CircleCheck, label: "완료" },
  info: { Icon: Info, label: "안내" },
  warn: { Icon: TriangleAlert, label: "주의" },
  danger: { Icon: CircleX, label: "오류" },
};

export function NoticeIcon({ tone, className }: { tone: keyof typeof markers; className?: string }) {
  const { Icon, label } = markers[tone];
  return <Icon size={16} role="img" aria-label={label} className={className} />;
}
