// 与网页标签和安装包共用 Airhand 图标。网页版也可能部署在子路径下。
export function Logo({ size = 28 }: { size?: number }) {
  return <img className="logo" src={`${import.meta.env.BASE_URL}icon.svg`} width={size} height={size} alt="" draggable={false} />;
}
