import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Badge } from "@/components/ui/badge";
import { Clock } from "lucide-react";
import { Skeleton } from "@/components/ui/skeleton";
import { useProjectTasks } from "@/hooks/useProjectTasks";
import type { ProjectTask } from "@/hooks/useProjectTasks";

export const TasksOverview = () => {
  const { data: tasks, isLoading } = useProjectTasks({
    assignedToCurrentUser: true,
    excludeStatuses: ["done"],
    limit: 5,
    orderBy: { column: "deadline", ascending: true, nullsFirst: false },
  });

  const taskList: ProjectTask[] = tasks ?? [];

  const getPriorityColor = (priority: string) => {
    switch (priority) {
      case "high":
        return "destructive";
      case "medium":
        return "default";
      default:
        return "secondary";
    }
  };

  return (
    <Card className="glass">
      <CardHeader>
        <CardTitle>My Tasks</CardTitle>
      </CardHeader>
      <CardContent className="space-y-3">
        {isLoading ? (
          Array.from({ length: 3 }).map((_, index) => (
            <div
              key={`task-skeleton-${index}`}
              className="flex items-center justify-between p-3 rounded-lg bg-card/50"
            >
              <div className="space-y-2 flex-1">
                <Skeleton className="h-4 w-3/4" />
                <Skeleton className="h-3 w-1/3" />
              </div>
              <Skeleton className="h-6 w-16" />
            </div>
          ))
        ) : taskList.length === 0 ? (
          <div className="text-center py-8 text-muted-foreground">
            <p>No pending tasks. You're all caught up! 🎉</p>
          </div>
        ) : (
          taskList.map((task) => (
            <div
              key={task.id}
              className="flex items-center justify-between p-3 rounded-lg bg-card/50 hover:bg-card transition-smooth"
            >
              <div className="space-y-1 flex-1">
                <p className="font-medium">{task.title}</p>
                {task.deadline && (
                  <div className="flex items-center gap-1 text-sm text-muted-foreground">
                    <Clock className="h-3 w-3" />
                    {new Date(task.deadline).toLocaleDateString()}
                  </div>
                )}
              </div>
              <div className="flex items-center gap-2">
                <Badge variant={getPriorityColor(task.priority)}>
                  {task.priority}
                </Badge>
              </div>
            </div>
          ))
        )}
      </CardContent>
    </Card>
  );
};
