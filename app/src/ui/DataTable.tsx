import type { ReactNode } from "react";
import s from "./DataTable.module.css";
export function DataTable<T>({
  rows,
  columns,
  rowKey,
  rowProps,
  label,
}: {
  rows: T[];
  columns: { key: string; title: string; render: (row: T) => ReactNode }[];
  rowKey: (row: T) => string;
  rowProps?: (row: T) => { title?: string; [name: `data-${string}`]: string };
  label: string;
}) {
  return (
    <table className={s.table} aria-label={label}>
      <thead>
        <tr>
          {columns.map((column) => (
            <th key={column.key} scope="col">
              {column.title}
            </th>
          ))}
        </tr>
      </thead>
      <tbody>
        {rows.map((row) => (
          <tr key={rowKey(row)} {...rowProps?.(row)}>
            {columns.map((column) => (
              <td key={column.key}>{column.render(row)}</td>
            ))}
          </tr>
        ))}
      </tbody>
    </table>
  );
}
