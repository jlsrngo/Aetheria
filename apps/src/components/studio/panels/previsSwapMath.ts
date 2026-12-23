
export interface ProxyInfo {
  proxyId: string;
  heroAssetId: string;
  objectCount: number;
  offset: [number, number, number];
}

export interface HeroInfo {
  id: string;
  label: string;
}

export function canSwap(proxy: ProxyInfo | null, heroId: string | null): boolean {
  return (
    proxy !== null &&
    heroId !== null &&
    heroId.length > 0 &&
    heroId !== proxy.proxyId
  );
}

export function swapSteps(proxy: ProxyInfo, hero: HeroInfo, markerCount: number): string[] {
  return [
    `Transfer root placement [${proxy.offset.join(", ")}] to hero '${hero.label}'`,
    `Move ${proxy.objectCount} object(s) from proxy '${proxy.proxyId}' into the hero collection`,
    `Repoint ${markerCount} timeline marker(s) from proxy to hero`,
    `Clear previs stand-in mark '${proxy.proxyId}' (hero asset: ${proxy.heroAssetId})`,
  ];
}
