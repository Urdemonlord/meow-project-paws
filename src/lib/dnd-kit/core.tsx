import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type PropsWithChildren,
} from "react";

export type UniqueIdentifier = string | number;

interface ActiveDescriptor {
  id: UniqueIdentifier;
  data?: Record<string, unknown> | null;
}

interface OverDescriptor {
  id: UniqueIdentifier;
  data?: Record<string, unknown> | null;
}

export interface DragEndEvent {
  active: {
    id: UniqueIdentifier;
    data: { current: Record<string, unknown> | null };
  };
  over: {
    id: UniqueIdentifier;
    data: { current: Record<string, unknown> | null };
  } | null;
}

interface DndManager {
  activeId: UniqueIdentifier | null;
  onDragStart: (descriptor: ActiveDescriptor) => void;
  setOver: (descriptor: OverDescriptor | null) => void;
  clearOver: (id: UniqueIdentifier) => void;
  finishDrag: () => void;
}

const DndContextInternal = createContext<DndManager | null>(null);

interface DndContextProps extends PropsWithChildren {
  onDragEnd?: (event: DragEndEvent) => void;
}

export const DndContext = ({ onDragEnd, children }: DndContextProps) => {
  const [active, setActive] = useState<ActiveDescriptor | null>(null);
  const overRef = useRef<OverDescriptor | null>(null);

  const handleDragStart = useCallback((descriptor: ActiveDescriptor) => {
    setActive(descriptor);
  }, []);

  const handleSetOver = useCallback((descriptor: OverDescriptor | null) => {
    overRef.current = descriptor;
  }, []);

  const handleClearOver = useCallback((id: UniqueIdentifier) => {
    if (overRef.current && overRef.current.id === id) {
      overRef.current = null;
    }
  }, []);

  const handleFinishDrag = useCallback(() => {
    if (!active) {
      return;
    }

    onDragEnd?.({
      active: {
        id: active.id,
        data: { current: active.data ?? null },
      },
      over: overRef.current
        ? {
            id: overRef.current.id,
            data: { current: overRef.current.data ?? null },
          }
        : null,
    });

    setActive(null);
    overRef.current = null;
  }, [active, onDragEnd]);

  const value = useMemo<DndManager>(
    () => ({
      activeId: active?.id ?? null,
      onDragStart: handleDragStart,
      setOver: handleSetOver,
      clearOver: handleClearOver,
      finishDrag: handleFinishDrag,
    }),
    [active?.id, handleClearOver, handleDragStart, handleFinishDrag, handleSetOver]
  );

  return <DndContextInternal.Provider value={value}>{children}</DndContextInternal.Provider>;
};

export const useDndManager = () => useContext(DndContextInternal);

interface UseDroppableOptions {
  id: UniqueIdentifier;
  data?: Record<string, unknown> | null;
}

export const useDroppable = ({ id, data }: UseDroppableOptions) => {
  const manager = useDndManager();
  const [isOver, setIsOver] = useState(false);
  const nodeRef = useRef<HTMLElement | null>(null);
  const dataRef = useRef<Record<string, unknown> | null | undefined>(data);

  useEffect(() => {
    dataRef.current = data;
  }, [data]);

  const setNodeRef = useCallback((element: HTMLElement | null) => {
    nodeRef.current = element;
  }, []);

  useEffect(() => {
    const node = nodeRef.current;
    if (!node) return;

    const handleDragEnter = (event: DragEvent) => {
      event.preventDefault();
      setIsOver(true);
      manager?.setOver({ id, data: dataRef.current ?? null });
    };

    const handleDragOver = (event: DragEvent) => {
      event.preventDefault();
      setIsOver(true);
      manager?.setOver({ id, data: dataRef.current ?? null });
    };

    const handleDragLeave = (event: DragEvent) => {
      const related = event.relatedTarget as Node | null;
      if (!related || !node.contains(related)) {
        setIsOver(false);
        manager?.clearOver(id);
      }
    };

    const handleDrop = (event: DragEvent) => {
      event.preventDefault();
      setIsOver(false);
      manager?.setOver({ id, data: dataRef.current ?? null });
    };

    node.addEventListener("dragenter", handleDragEnter);
    node.addEventListener("dragover", handleDragOver);
    node.addEventListener("dragleave", handleDragLeave);
    node.addEventListener("drop", handleDrop);

    return () => {
      node.removeEventListener("dragenter", handleDragEnter);
      node.removeEventListener("dragover", handleDragOver);
      node.removeEventListener("dragleave", handleDragLeave);
      node.removeEventListener("drop", handleDrop);
    };
  }, [id, manager]);

  return { setNodeRef, isOver };
};

