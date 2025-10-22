import { useCallback, useEffect, useMemo, useState } from "react";
import { supabase } from "@/integrations/supabase/client";
import { useToast } from "@/hooks/use-toast";
import { getErrorMessage } from "@/lib/utils";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Badge } from "@/components/ui/badge";
import { Progress } from "@/components/ui/progress";
import { Avatar, AvatarFallback, AvatarImage } from "@/components/ui/avatar";
import { Loader2, ClipboardList } from "lucide-react";

interface ProfileSummary {
  id: string;
  full_name: string | null;
  username: string | null;
  avatar_url: string | null;
}

interface TaskAssignment {
  id: string;
  title: string;
  status: string;
  priority: string;
  deadline: string | null;
  assigned_to: string | null;
  assignee?: ProfileSummary | null;
}

interface ProjectMember {
  id: string;
  user_id: string;
  profiles?: ProfileSummary | null;
}

interface ProjectTaskAssignmentsProps {
  projectId: string;
  onAssignmentsChange?: () => void;
}

const statusVariants: Record<string, "default" | "secondary" | "outline" | "destructive"> = {
  todo: "secondary",
  in_progress: "outline",
  done: "default",
};

const priorityLabels: Record<string, string> = {
  high: "High",
  medium: "Medium",
  low: "Low",
};

const ProjectTaskAssignments = ({ projectId, onAssignmentsChange }: ProjectTaskAssignmentsProps) => {
  const { toast } = useToast();
  const [tasks, setTasks] = useState<TaskAssignment[]>([]);
  const [members, setMembers] = useState<ProjectMember[]>([]);
  const [isLoading, setIsLoading] = useState(true);
  const [updatingTaskId, setUpdatingTaskId] = useState<string | null>(null);

  const fetchAssignments = useCallback(async () => {
    setIsLoading(true);
    try {
      const { data: taskData, error: taskError } = await supabase
        .from("tasks")
        .select("id, title, status, priority, deadline, assigned_to")
        .eq("project_id", projectId)
        .order("created_at", { ascending: false });

      if (taskError) throw taskError;

      let enrichedTasks: TaskAssignment[] = taskData || [];

      const assignedIds = Array.from(
        new Set(enrichedTasks.map((task) => task.assigned_to).filter((id): id is string => Boolean(id)))
      );

      if (assignedIds.length > 0) {
        const { data: assignedProfiles, error: profilesError } = await supabase
          .from("profiles")
          .select("id, full_name, username, avatar_url")
          .in("id", assignedIds);

        if (profilesError) throw profilesError;

        const profileMap = new Map((assignedProfiles || []).map((profile) => [profile.id, profile]));
        enrichedTasks = enrichedTasks.map((task) => ({
          ...task,
          assignee: task.assigned_to ? profileMap.get(task.assigned_to) || null : null,
        }));
      } else {
        enrichedTasks = enrichedTasks.map((task) => ({ ...task, assignee: null }));
      }

      setTasks(enrichedTasks);

      const { data: memberData, error: memberError } = await supabase
        .from("project_members")
        .select("id, user_id")
        .eq("project_id", projectId);

      if (memberError) throw memberError;

      if (memberData && memberData.length > 0) {
        const memberIds = memberData.map((member) => member.user_id);
        const { data: memberProfiles, error: memberProfilesError } = await supabase
          .from("profiles")
          .select("id, full_name, username, avatar_url")
          .in("id", memberIds);

        if (memberProfilesError) throw memberProfilesError;

        const profilesMap = new Map((memberProfiles || []).map((profile) => [profile.id, profile]));
        const membersWithProfiles = memberData.map((member) => ({
          ...member,
          profiles: profilesMap.get(member.user_id) || null,
        }));
        setMembers(membersWithProfiles);
      } else {
        setMembers([]);
      }
    } catch (error: unknown) {
      toast({
        variant: "destructive",
        title: "Error",
        description: getErrorMessage(error),
      });
    } finally {
      setIsLoading(false);
    }
  }, [projectId, toast]);

  useEffect(() => {
    void fetchAssignments();
  }, [fetchAssignments]);

  const handleAssignTask = async (taskId: string, value: string) => {
    const assignedTo = value === "unassigned" ? null : value;
    setUpdatingTaskId(taskId);
    try {
      const { error } = await supabase
        .from("tasks")
        .update({ assigned_to: assignedTo })
        .eq("id", taskId);

      if (error) throw error;

      toast({
        title: "Assignment updated",
        description: assignedTo ? "Task assigned successfully" : "Task unassigned",
      });

      await fetchAssignments();
      if (onAssignmentsChange) {
        await onAssignmentsChange();
      }
    } catch (error: unknown) {
      toast({
        variant: "destructive",
        title: "Error",
        description: getErrorMessage(error),
      });
    } finally {
      setUpdatingTaskId(null);
    }
  };

  const getAssigneeName = (assignee?: ProfileSummary | null) => {
    if (!assignee) return "Belum ada";
    return assignee.full_name || assignee.username || "Tanpa nama";
  };

  const getAssigneeInitials = (assignee?: ProfileSummary | null) => {
    const source = assignee?.full_name || assignee?.username || "";
    if (!source) return "??";
    return source
      .split(" ")
      .map((part) => part[0])
      .join("")
      .slice(0, 2)
      .toUpperCase();
  };

  const progress = useMemo(() => {
    if (tasks.length === 0) return 0;
    const completed = tasks.filter((task) => task.status === "done").length;
    return Math.round((completed / tasks.length) * 100);
  }, [tasks]);

  return (
    <Card className="glass">
      <CardHeader>
        <div className="flex flex-col gap-4">
          <div className="flex items-center justify-between">
            <CardTitle className="flex items-center gap-2">
              <ClipboardList className="h-5 w-5" />
              Task Assignments
            </CardTitle>
            <span className="text-sm text-muted-foreground">
              {tasks.length > 0 ? `${tasks.filter((task) => task.status === "done").length}/${tasks.length} selesai` : "0 tugas"}
            </span>
          </div>
          <div className="space-y-2">
            <div className="flex items-center justify-between text-sm text-muted-foreground">
              <span>Progress Tim</span>
              <span>{progress}%</span>
            </div>
            <Progress value={progress} className="h-2" />
          </div>
        </div>
      </CardHeader>
      <CardContent>
        {isLoading ? (
          <div className="flex items-center justify-center py-10">
            <Loader2 className="h-6 w-6 animate-spin text-muted-foreground" />
          </div>
        ) : tasks.length === 0 ? (
          <p className="text-center text-muted-foreground py-6">
            Belum ada tugas untuk diatur. Tambahkan tugas terlebih dahulu.
          </p>
        ) : (
          <div className="space-y-4">
            {tasks.map((task) => (
              <div
                key={task.id}
                className="rounded-lg border border-border/50 bg-card/50 p-4 shadow-sm"
              >
                <div className="flex flex-col gap-4 md:flex-row md:items-center md:justify-between">
                  <div className="space-y-2">
                    <div className="flex items-center gap-2">
                      <p className="font-medium">{task.title}</p>
                      <Badge variant={statusVariants[task.status] || "outline"} className="capitalize">
                        {task.status.replace("_", " ")}
                      </Badge>
                      <Badge variant="secondary" className="capitalize">
                        {priorityLabels[task.priority] || task.priority}
                      </Badge>
                    </div>
                    <div className="flex items-center gap-2 text-xs text-muted-foreground">
                      <Avatar className="h-6 w-6">
                        <AvatarImage src={task.assignee?.avatar_url || ""} />
                        <AvatarFallback className="bg-primary/10 text-primary">
                          {getAssigneeInitials(task.assignee)}
                        </AvatarFallback>
                      </Avatar>
                      <span>
                        Ditugaskan ke <span className="font-medium text-foreground">{getAssigneeName(task.assignee)}</span>
                      </span>
                    </div>
                    {task.deadline && (
                      <p className="text-xs text-muted-foreground">
                        Deadline: {new Date(task.deadline).toLocaleDateString()}
                      </p>
                    )}
                  </div>
                  <Select
                    value={task.assigned_to ?? "unassigned"}
                    onValueChange={(value) => handleAssignTask(task.id, value)}
                    disabled={updatingTaskId === task.id || members.length === 0}
                  >
                    <SelectTrigger className="w-full md:w-56">
                      <SelectValue placeholder="Pilih anggota" />
                    </SelectTrigger>
                    <SelectContent>
                      <SelectItem value="unassigned">Belum ada</SelectItem>
                      {members.map((member) => (
                        <SelectItem key={member.id} value={member.user_id}>
                          {member.profiles?.full_name || member.profiles?.username || "Tanpa nama"}
                        </SelectItem>
                      ))}
                    </SelectContent>
                  </Select>
                </div>
              </div>
            ))}
          </div>
        )}
      </CardContent>
    </Card>
  );
};

export default ProjectTaskAssignments;
