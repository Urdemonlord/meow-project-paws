import { useEffect, useMemo, useState, type ReactNode } from "react";
import { DndContext, DragEndEvent, useDroppable } from "@dnd-kit/core";
import {
  SortableContext,
  arrayMove,
  useSortable,
  verticalListSortingStrategy,
} from "@dnd-kit/sortable";
import { CSS } from "@dnd-kit/utilities";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Button, buttonVariants } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Label } from "@/components/ui/label";
import { Badge } from "@/components/ui/badge";
import { Textarea } from "@/components/ui/textarea";
import { Avatar, AvatarFallback, AvatarImage } from "@/components/ui/avatar";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { supabase } from "@/integrations/supabase/client";
import { useToast } from "@/hooks/use-toast";
import {
  ChevronDown,
  ChevronUp,
  Columns,
  Filter,
  LayoutGrid,
  MoreHorizontal,
  Plus,
  Trash2,
} from "lucide-react";
import { cn, getErrorMessage } from "@/lib/utils";

type TaskStatus = "todo" | "in_progress" | "done";

const COLUMN_META: Record<
  TaskStatus,
  { title: string; description: string; accent: string }
> = {
  todo: {
    title: "To Do",
    description: "Tasks waiting to be picked up",
    accent: "border-l-blue-500",
  },
  in_progress: {
    title: "In Progress",
    description: "Currently being worked on",
    accent: "border-l-amber-500",
  },
  done: {
    title: "Done",
    description: "Completed tasks",
    accent: "border-l-emerald-500",
  },
};

export interface ProjectTask {
  id: string;
  title: string;
  status: TaskStatus;
  priority: string;
  deadline: string | null;
  assigned_to: string | null;
  description?: string | null;
  profiles?: {
    id: string;
    full_name: string | null;
    username: string | null;
    avatar_url: string | null;
  } | null;
}

interface ProjectKanbanBoardProps {
  projectId: string;
  tasks: ProjectTask[];
  onTasksChange: () => Promise<void> | void;
}

type ColumnState = Record<TaskStatus, ProjectTask[]>;

const defaultColumnState: ColumnState = {
  todo: [],
  in_progress: [],
  done: [],
};

const getPriorityBadgeVariant = (priority: string) => {
  switch (priority) {
    case "high":
      return "destructive" as const;
    case "medium":
      return "default" as const;
    default:
      return "secondary" as const;
  }
};

const SortableTaskCard = ({
  task,
  columnId,
  onDelete,
}: {
  task: ProjectTask;
  columnId: TaskStatus;
  onDelete: (task: ProjectTask) => void;
}) => {
  const {
    attributes,
    listeners,
    setNodeRef,
    transform,
    transition,
    isDragging,
  } = useSortable({
    id: task.id,
    data: { columnId },
  });

  const style = {
    transform: CSS.Transform.toString(transform),
    transition,
  };

  return (
    <div
      ref={setNodeRef}
      style={style}
      className={cn(
        "rounded-xl border border-border/40 bg-white/90 p-3 shadow-sm transition-all dark:bg-slate-950/80",
        "hover:-translate-y-0.5 hover:border-border/70 hover:shadow-md cursor-grab active:cursor-grabbing",
        isDragging && "ring-2 ring-primary/60 border-primary/60 shadow-lg"
      )}
      {...attributes}
      {...listeners}
    >
      <div className="flex items-start justify-between gap-2">
        <div className="min-w-0 flex-1 space-y-1">
          <h3 className="text-sm font-semibold leading-tight text-foreground/90">
            {task.title}
          </h3>
          {task.description && (
            <p className="mt-1 text-xs text-muted-foreground line-clamp-3">
              {task.description}
            </p>
          )}
        </div>
        <Button
          variant="ghost"
          size="icon"
          className="h-7 w-7 text-muted-foreground hover:text-destructive"
          onClick={() => onDelete(task)}
        >
          <Trash2 className="h-4 w-4" />
        </Button>
      </div>

      <div className="mt-3 flex flex-wrap items-center gap-2 text-xs">
        <Badge
          variant={getPriorityBadgeVariant(task.priority)}
          className="rounded-full bg-opacity-90 px-2 py-0.5 uppercase tracking-wide"
        >
          {task.priority}
        </Badge>
        {task.deadline && (
          <span className="rounded-full bg-muted px-2 py-0.5 text-[10px] font-medium text-muted-foreground">
            Due {new Date(task.deadline).toLocaleDateString()}
          </span>
        )}
        {task.profiles && (
          <span className="flex items-center gap-1 rounded-full bg-muted px-2 py-0.5 text-[10px] font-medium text-muted-foreground">
            <Avatar className="h-4 w-4">
              <AvatarImage src={task.profiles.avatar_url || undefined} />
              <AvatarFallback>
                {task.profiles.full_name?.[0] || task.profiles.username?.[0] || "?"}
              </AvatarFallback>
            </Avatar>
            {task.profiles.full_name || task.profiles.username || "Unknown"}
          </span>
        )}
      </div>
    </div>
  );
};

const KanbanColumn = ({
  status,
  tasks,
  title,
  description,
  accent,
  count,
  children,
  footer,
}: {
  status: TaskStatus;
  tasks: ProjectTask[];
  title: string;
  description: string;
  accent: string;
  count: number;
  children: ReactNode;
  footer?: ReactNode;
}) => {
  const { setNodeRef, isOver } = useDroppable({
    id: status,
    data: { columnId: status },
  });

  return (
    <Card
      className={cn(
        "glass relative flex h-full w-72 min-w-[18rem] flex-shrink-0 flex-col border border-border/40 border-l-4",
        "bg-white/80 shadow-sm transition-all hover:border-border/60 dark:bg-slate-950/60",
        accent,
        isOver && "ring-2 ring-primary/60"
      )}
    >
      <CardHeader className="space-y-2 pb-3">
        <div className="flex items-start justify-between gap-2">
          <div className="flex flex-col gap-1">
            <CardTitle className="flex items-center gap-2 text-base font-semibold">
              <span>{title}</span>
              <span className="rounded-full bg-muted px-2 py-0.5 text-[11px] font-medium text-muted-foreground">
                {count}
              </span>
            </CardTitle>
            <span className="text-xs font-normal text-muted-foreground">{description}</span>
          </div>
          <Button
            variant="ghost"
            size="icon"
            className="h-8 w-8 text-muted-foreground hover:text-foreground"
          >
            <MoreHorizontal className="h-4 w-4" />
          </Button>
        </div>
      </CardHeader>
      <CardContent className="flex flex-1 flex-col gap-4 overflow-hidden px-4 pb-4">
        <div ref={setNodeRef} className="flex-1 space-y-3 overflow-y-auto pr-1">
          <SortableContext items={tasks.map((task) => task.id)} strategy={verticalListSortingStrategy}>
            {children}
          </SortableContext>
        </div>
        {footer && <div>{footer}</div>}
      </CardContent>
    </Card>
  );
};

export const ProjectKanbanBoard = ({
  projectId,
  tasks,
  onTasksChange,
}: ProjectKanbanBoardProps) => {
  const { toast } = useToast();
  const [columnState, setColumnState] = useState<ColumnState>(defaultColumnState);
  const [newTaskTitle, setNewTaskTitle] = useState<Record<TaskStatus, string>>({
    todo: "",
    in_progress: "",
    done: "",
  });
  const [newTaskDescription, setNewTaskDescription] = useState<Record<TaskStatus, string>>({
    todo: "",
    in_progress: "",
    done: "",
  });
  const [newTaskPriority, setNewTaskPriority] = useState<Record<TaskStatus, string>>({
    todo: "medium",
    in_progress: "medium",
    done: "medium",
  });
  const [newTaskDeadline, setNewTaskDeadline] = useState<Record<TaskStatus, string>>({
    todo: "",
    in_progress: "",
    done: "",
  });
  const [isAdding, setIsAdding] = useState<Record<TaskStatus, boolean>>({
    todo: false,
    in_progress: false,
    done: false,
  });
  const [isAddingCard, setIsAddingCard] = useState<Record<TaskStatus, boolean>>({
    todo: false,
    in_progress: false,
    done: false,
  });
  const [showAdvancedForm, setShowAdvancedForm] = useState<Record<TaskStatus, boolean>>({
    todo: false,
    in_progress: false,
    done: false,
  });

  useEffect(() => {
    setColumnState({
      todo: tasks.filter((task) => task.status === "todo"),
      in_progress: tasks.filter((task) => task.status === "in_progress"),
      done: tasks.filter((task) => task.status === "done"),
    });
  }, [tasks]);

  const resetNewTaskForm = (status: TaskStatus) => {
    setNewTaskTitle((prev) => ({ ...prev, [status]: "" }));
    setNewTaskDescription((prev) => ({ ...prev, [status]: "" }));
    setNewTaskPriority((prev) => ({ ...prev, [status]: "medium" }));
    setNewTaskDeadline((prev) => ({ ...prev, [status]: "" }));
    setShowAdvancedForm((prev) => ({ ...prev, [status]: false }));
  };

  const handleCreateTask = async (status: TaskStatus) => {
    if (!newTaskTitle[status]) {
      toast({
        variant: "destructive",
        title: "Title required",
        description: "Please provide a title before creating a task.",
      });
      return;
    }

    setIsAdding((prev) => ({ ...prev, [status]: true }));

    try {
      const { data: auth } = await supabase.auth.getUser();
      if (!auth.user) {
        throw new Error("You must be signed in to create tasks.");
      }

      const { error } = await supabase.from("tasks").insert({
        project_id: projectId,
        title: newTaskTitle[status],
        description: newTaskDescription[status] || null,
        priority: newTaskPriority[status],
        status,
        deadline: newTaskDeadline[status] || null,
        created_by: auth.user.id,
      });

      if (error) throw error;

      toast({
        title: "Task added",
        description: "Created a new task in " + COLUMN_META[status].title + ".",
      });

      resetNewTaskForm(status);
      await onTasksChange();
    } catch (error: unknown) {
      toast({
        variant: "destructive",
        title: "Failed to create task",
        description: getErrorMessage(error),
      });
    } finally {
      setIsAdding((prev) => ({ ...prev, [status]: false }));
    }
  };

  const [taskPendingDelete, setTaskPendingDelete] = useState<ProjectTask | null>(null);

  const handleDeleteTaskRequest = (task: ProjectTask) => {
    setTaskPendingDelete(task);
  };

  const handleConfirmDeleteTask = async () => {
    if (!taskPendingDelete) {
      return;
    }

    try {
      const { error } = await supabase.from("tasks").delete().eq("id", taskPendingDelete.id);

      if (error) throw error;

      toast({
        title: "Task deleted",
        description: 'Removed "' + taskPendingDelete.title + '" from the board.',
      });

      setTaskPendingDelete(null);
      await onTasksChange();
    } catch (error: unknown) {
      toast({
        variant: "destructive",
        title: "Failed to delete task",
        description: getErrorMessage(error),
      });
    }
  };

  const updateTaskStatus = async (taskId: string, status: TaskStatus) => {
    try {
      const { error } = await supabase
        .from("tasks")
        .update({ status })
        .eq("id", taskId);

      if (error) throw error;

      toast({
        title: "Task updated",
        description: "Status changed to " + COLUMN_META[status].title + ".",
      });

      await onTasksChange();
    } catch (error: unknown) {
      toast({
        variant: "destructive",
        title: "Failed to move task",
        description: getErrorMessage(error),
      });
    }
  };

  const handleDragEnd = async (event: DragEndEvent) => {
    const { active, over } = event;

    if (!over) return;

    const activeId = active.id as string;
    const sourceColumn = active.data.current?.columnId as TaskStatus | undefined;

    const fallbackColumn = over.id as string;
    const overColumn =
      (over.data?.current?.columnId as TaskStatus | undefined) ??
      (["todo", "in_progress", "done"].includes(fallbackColumn)
        ? (fallbackColumn as TaskStatus)
        : undefined);

    if (!sourceColumn || !overColumn) return;

    setColumnState((prev) => {
      const next: ColumnState = {
        todo: [...prev.todo],
        in_progress: [...prev.in_progress],
        done: [...prev.done],
      };

      if (sourceColumn === overColumn) {
        const columnTasks = next[sourceColumn];
        const oldIndex = columnTasks.findIndex((task) => task.id === activeId);
        const overId = over.id as string;
        if (oldIndex === -1) return prev;

        const newIndex = columnTasks.findIndex((task) => task.id === overId);

        if (newIndex === -1) {
          const reordered = [...columnTasks];
          const [movedTask] = reordered.splice(oldIndex, 1);
          reordered.push(movedTask);
          next[sourceColumn] = reordered;
          return next;
        }

        next[sourceColumn] = arrayMove(columnTasks, oldIndex, newIndex);
        return next;
      }

      const sourceTasks = next[sourceColumn];
      const destinationTasks = next[overColumn];
      const movingIndex = sourceTasks.findIndex((task) => task.id === activeId);
      if (movingIndex === -1) return prev;

      const [movingTask] = sourceTasks.splice(movingIndex, 1);
      const overIndex = destinationTasks.findIndex((task) => task.id === over.id);
      const insertIndex = overIndex === -1 ? destinationTasks.length : overIndex;
      destinationTasks.splice(insertIndex, 0, { ...movingTask, status: overColumn });

      next[sourceColumn] = sourceTasks;
      next[overColumn] = destinationTasks;
      return next;
    });

    if (sourceColumn !== overColumn) {
      await updateTaskStatus(activeId, overColumn);
    }
  };

  const renderAddTaskSection = (status: TaskStatus) => {
    if (!isAddingCard[status]) {
      return (
        <Button
          variant="ghost"
          className="w-full justify-start gap-2 rounded-lg bg-muted/30 text-sm font-medium text-muted-foreground hover:bg-muted/50 hover:text-foreground"
          onClick={() =>
            setIsAddingCard((prev) => ({ ...prev, [status]: true }))
          }
        >
          <Plus className="h-4 w-4" />
          Add card
        </Button>
      );
    }

    return (
      <div className="space-y-3 rounded-xl bg-muted/30 p-3 ring-1 ring-border/60">
        <Textarea
          value={newTaskTitle[status]}
          onChange={(event) =>
            setNewTaskTitle((prev) => ({ ...prev, [status]: event.target.value }))
          }
          placeholder="Enter a title for this card"
          className="min-h-[60px] resize-none text-sm"
        />

        {showAdvancedForm[status] && (
          <div className="space-y-3 rounded-lg bg-background/70 p-3 shadow-inner">
            <div className="space-y-1.5">
              <Label htmlFor={"new-description-" + status}>Description</Label>
              <Textarea
                id={"new-description-" + status}
                value={newTaskDescription[status]}
                onChange={(event) =>
                  setNewTaskDescription((prev) => ({
                    ...prev,
                    [status]: event.target.value,
                  }))
                }
                placeholder="Add more context"
                rows={3}
                className="resize-none text-sm"
              />
            </div>
            <div className="grid gap-3 sm:grid-cols-2">
              <div className="space-y-1.5">
                <Label htmlFor={"new-priority-" + status}>Priority</Label>
                <Select
                  value={newTaskPriority[status]}
                  onValueChange={(value) =>
                    setNewTaskPriority((prev) => ({ ...prev, [status]: value }))
                  }
                >
                  <SelectTrigger id={"new-priority-" + status}>
                    <SelectValue placeholder="Priority" />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value="low">Low</SelectItem>
                    <SelectItem value="medium">Medium</SelectItem>
                    <SelectItem value="high">High</SelectItem>
                  </SelectContent>
                </Select>
              </div>
              <div className="space-y-1.5">
                <Label htmlFor={"new-deadline-" + status}>Deadline</Label>
                <Input
                  id={"new-deadline-" + status}
                  type="date"
                  value={newTaskDeadline[status]}
                  onChange={(event) =>
                    setNewTaskDeadline((prev) => ({
                      ...prev,
                      [status]: event.target.value,
                    }))
                  }
                />
              </div>
            </div>
          </div>
        )}

        <div className="flex flex-wrap items-center gap-2">
          <Button
            size="sm"
            onClick={() => handleCreateTask(status)}
            disabled={isAdding[status]}
            className="gap-1"
          >
            {isAdding[status] ? "Saving..." : "Add card"}
          </Button>
          <Button
            size="sm"
            variant="ghost"
            onClick={() => {
              resetNewTaskForm(status);
              setIsAddingCard((prev) => ({ ...prev, [status]: false }));
            }}
          >
            Cancel
          </Button>
          <Button
            size="sm"
            variant="ghost"
            className="ml-auto gap-1 text-muted-foreground hover:text-foreground"
            onClick={() =>
              setShowAdvancedForm((prev) => ({
                ...prev,
                [status]: !prev[status],
              }))
            }
          >
            {showAdvancedForm[status] ? (
              <>
                <ChevronUp className="h-4 w-4" /> Hide options
              </>
            ) : (
              <>
                <ChevronDown className="h-4 w-4" /> More options
              </>
            )}
          </Button>
        </div>
      </div>
    );
  };

  const renderColumn = (status: TaskStatus) => {
    const { title, description, accent } = COLUMN_META[status];
    const tasksInColumn = columnState[status];

    return (
      <div key={status} className="flex flex-col gap-3">
        <KanbanColumn
          status={status}
          tasks={tasksInColumn}
          title={title}
          description={description}
          accent={accent}
          count={tasksInColumn.length}
          footer={renderAddTaskSection(status)}
        >
          {tasksInColumn.length === 0 && (
            <div className="rounded-lg border border-dashed border-border/60 bg-muted/40 p-4 text-center text-sm text-muted-foreground">
              Drop tasks here or create a new one.
            </div>
          )}
          {tasksInColumn.map((task) => (
            <SortableTaskCard
              key={task.id}
              task={task}
              columnId={status}
              onDelete={handleDeleteTaskRequest}
            />
          ))}
        </KanbanColumn>
      </div>
    );
  };

  const columns = useMemo(() => Object.keys(COLUMN_META) as TaskStatus[], []);

  return (
    <div className="glass relative h-full w-full overflow-hidden rounded-3xl border border-border/60 bg-gradient-to-br from-sky-50/80 via-white to-purple-50/60 dark:from-slate-950 dark:via-slate-950 dark:to-slate-900">
      <div className="flex flex-wrap items-center justify-between gap-4 border-b border-border/50 bg-white/60 px-6 py-4 backdrop-blur dark:bg-slate-950/70">
        <div className="flex flex-col gap-2">
          <div className="flex items-center gap-2 text-xs font-semibold uppercase tracking-wide text-primary/80">
            <span className="rounded-md bg-primary/10 px-2 py-1">Board View</span>
            <span className="text-muted-foreground">Inspired by Trello</span>
          </div>
          <h2 className="text-xl font-semibold text-foreground">Kanban Board</h2>
          <p className="text-sm text-muted-foreground">
            Drag cards between columns, add new work items instantly, and keep priorities aligned.
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button variant="outline" size="sm" className="gap-2">
            <Filter className="h-4 w-4" />
            Filter
          </Button>
          <Button variant="outline" size="sm" className="gap-2">
            <Columns className="h-4 w-4" />
            Group by
          </Button>
          <Button variant="secondary" size="sm" className="gap-2">
            <LayoutGrid className="h-4 w-4" />
            Board settings
          </Button>
        </div>
      </div>
      <div className="h-full overflow-x-auto px-4 pb-6 pt-6">
        <DndContext onDragEnd={handleDragEnd}>
          <div className="flex min-h-[30rem] gap-6 pb-6">
            {columns.map((column) => renderColumn(column))}
          </div>
        </DndContext>
      </div>
      <AlertDialog
        open={Boolean(taskPendingDelete)}
        onOpenChange={(open) => {
          if (!open) {
            setTaskPendingDelete(null);
          }
        }}
      >
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Delete task</AlertDialogTitle>
            <AlertDialogDescription>
              Are you sure you want to delete
              {" "}
              <span className="font-semibold text-foreground">&ldquo;{taskPendingDelete?.title}&rdquo;</span>?
              This action cannot be undone.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Cancel</AlertDialogCancel>
            <AlertDialogAction
              className={buttonVariants({ variant: "destructive" })}
              onClick={handleConfirmDeleteTask}
            >
              Delete
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </div>
  );
};

export default ProjectKanbanBoard;

