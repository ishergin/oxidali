interface CrumbsProps {
  up: string
  list: string
  here?: string
}

export function Crumbs({ up, list, here }: CrumbsProps) {
  return (
    <nav class="crumbs" aria-label="Path">
      <a href={up}>{list}</a>
      {here !== undefined && ` / ${here}`}
    </nav>
  )
}
