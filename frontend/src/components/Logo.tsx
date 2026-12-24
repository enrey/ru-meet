import React from "react";
import Image from "next/image";
import { Dialog, DialogContent, DialogTitle, DialogTrigger } from "./ui/dialog";
import { VisuallyHidden } from "./ui/visually-hidden";
import { About } from "./About";
import { useI18n } from "@/lib/i18n";
import { useAppVersion } from "@/hooks/useAppVersion";
import { useUpdateCheckContext } from "./UpdateCheckProvider";

const Logo = React.forwardRef<HTMLButtonElement>(
  (_props, ref) => {
    const { t } = useI18n();
    const appVersion = useAppVersion();
    const { showUpdatePreview } = useUpdateCheckContext();
    const handleClick = (event: React.MouseEvent<HTMLButtonElement>) => {
      if (!event.shiftKey) return;
      event.preventDefault();
      void showUpdatePreview();
    };
    return (
      <Dialog aria-describedby={undefined}>
        <DialogTrigger asChild>
          <button
            ref={ref}
            type="button"
            onClick={handleClick}
            title={appVersion ? `Ru-Meet v${appVersion}` : undefined}
            className="flex shrink-0 items-center gap-2 rounded-lg py-1 pl-1 pr-2 text-left transition-colors hover:bg-slate-100 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
            aria-label={t('About Ru-Meet')}
          >
            <Image src="/app-icon.png" alt="" width={32} height={32} className="shrink-0 object-contain" priority />
            <span className="text-base font-bold tracking-tight text-slate-900">Ru-Meet</span>
          </button>
        </DialogTrigger>
        <DialogContent aria-describedby={undefined}>
          <VisuallyHidden>
            <DialogTitle>{t('About Ru-Meet')}</DialogTitle>
          </VisuallyHidden>
          <About />
        </DialogContent>
      </Dialog>
    );
  },
);

Logo.displayName = "Logo";

export default Logo;
