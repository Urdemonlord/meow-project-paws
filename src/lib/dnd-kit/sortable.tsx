import {
  useCallback,
  useMemo,
  type DragEvent as ReactDragEvent,
  type ReactNode,
} from "react";
import type { UniqueIdentifier } from "./core";
import { useDndManager } from "./core";

interface UseSortableOptions {
  id: UniqueIdentifier;
  data?: Record<string, unknown> | null;
}

export const useSortable = ({ id, data }: UseSortableOptions) => {
  const manager = useDndManager();

  const handleDragStart = useCallback(
    (event: ReactDragEvent<HTMLElement>) => {
      event.dataTransfer?.setData("text/plain", String(id));
      manager?.onDragStart({ id, data: data ?? null });
      manager?.setOver({ id, data: data ?? null });
    },
    [data, id, manager]
  );

  const handleDragEnd = useCallback(
    (event: ReactDragEvent<HTMLElement>) => {
      event.preventDefault();
      manager?.finishDrag();
    },
    [manager]
  );

  const handleDragEnter = useCallback(() => {
    manager?.setOver({ id, data: data ?? null });
  }, [data, id, manager]);

  const handleDragOver = useCallback((event: ReactDragEvent<HTMLElement>) => {
    event.preventDefault();
    manager?.setOver({ id, data: data ?? null });
  }, [data, id, manager]);

  const listeners = useMemo(
    () => ({
      onDragStart: handleDragStart,
      onDragEnd: handleDragEnd,
      onDragEnter: handleDragEnter,
      onDragOver: handleDragOver,
    }),
    [handleDragEnd, handleDragEnter, handleDragOver, handleDragStart]
  );

  return {
    attributes: { draggable: true },
    listeners,
    setNodeRef: (node: HTMLElement | null) => {
      if (node) {
        node.setAttribute("draggable", "true");
      }
    },
    transform: null,
    transition: undefined as string | undefined,
    isDragging: manager?.activeId === id,
  };
};

interface SortableContextProps {
  items: UniqueIdentifier[];
  strategy?: (params: { items: UniqueIdentifier[] }) => UniqueIdentifier[];
  children: ReactNode;
}

export const SortableContext = ({ children }: SortableContextProps) => <>{children}</>;

export const arrayMove = <T,>(array: T[], from: number, to: number) => {
  const newArray = [...array];
  const startIndex = from < 0 ? newArray.length + from : from;
  const endIndex = to < 0 ? newArray.length + to : to;
  if (startIndex < 0 || startIndex >= newArray.length) return newArray;
  const [item] = newArray.splice(startIndex, 1);
  newArray.splice(endIndex, 0, item);
  return newArray;
};

export const verticalListSortingStrategy = () => [];

